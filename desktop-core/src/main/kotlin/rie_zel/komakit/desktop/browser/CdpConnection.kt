package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.io.Closeable
import java.io.IOException
import java.net.Proxy
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

class CdpException(message: String) : IOException(message)

data class CdpEvent(val method: String, val params: JsonObject, val sessionId: String?)

/** A Chrome DevTools Protocol client over one WebSocket. Thread safe. */
class CdpConnection private constructor(url: String) : Closeable {
    private class Pending(val method: String, val reply: CompletableFuture<JsonObject>)

    private class Subscription(val sessionId: String?, val listener: (CdpEvent) -> Unit)

    // Its own client: no cookie jar, cache or app interceptors, and never through a proxy.
    private val client = OkHttpClient.Builder()
        .proxy(Proxy.NO_PROXY)
        .readTimeout(0, TimeUnit.SECONDS)
        .build()
    private val ids = AtomicInteger()
    private val pending = ConcurrentHashMap<Int, Pending>()
    private val subscriptions = CopyOnWriteArrayList<Subscription>()
    private val opened = CompletableFuture<Unit>()
    private val sendLock = Any()

    @Volatile
    var isOpen: Boolean = true
        private set

    private val socket: WebSocket = client.newWebSocket(
        Request.Builder().url(url).build(),
        object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                opened.complete(Unit)
            }

            override fun onMessage(webSocket: WebSocket, text: String) = receive(text)

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(code, null)
                fail("The browser closed the connection")
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) =
                fail("The browser closed the connection")

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) =
                fail("Lost the connection to the browser: ${t.message}")
        },
    )

    /**
     * Sends a command without waiting. The future completes on the socket's reader thread, so anything chained
     * onto it must not block or use [call].
     */
    fun send(method: String, params: JsonObject = EMPTY, sessionId: String? = null): CompletableFuture<JsonObject> =
        dispatch(ids.incrementAndGet(), method, params, sessionId)

    /** Sends a command and waits for its reply. Never call this from an event listener. */
    fun call(
        method: String,
        params: JsonObject = EMPTY,
        sessionId: String? = null,
        timeout: Duration = 10.seconds,
    ): JsonObject {
        val id = ids.incrementAndGet()
        val reply = dispatch(id, method, params, sessionId)
        return try {
            reply.get(timeout.inWholeMilliseconds, TimeUnit.MILLISECONDS)
        } catch (e: ExecutionException) {
            throw CdpException(e.cause?.message ?: "$method failed")
        } catch (_: TimeoutException) {
            throw CdpException("$method: no reply within $timeout")
        } finally {
            pending.remove(id)
        }
    }

    /**
     * Listens to the events of one session, or with a null [sessionId] to the browser's own events.
     * The listener runs on the socket's reader thread: it must never block or use [call]. Use [send] or
     * an executor of your own.
     */
    fun onEvent(sessionId: String?, listener: (CdpEvent) -> Unit): Closeable {
        val subscription = Subscription(sessionId, listener)
        subscriptions.add(subscription)
        return Closeable { subscriptions.remove(subscription) }
    }

    override fun close() {
        fail("The browser connection is closed")
        socket.cancel()
        client.dispatcher.executorService.shutdown()
        client.connectionPool.evictAll()
    }

    private fun dispatch(id: Int, method: String, params: JsonObject, sessionId: String?): CompletableFuture<JsonObject> {
        val reply = CompletableFuture<JsonObject>()
        val message = buildJsonObject {
            put("id", id)
            put("method", method)
            put("params", params)
            if (sessionId != null) put("sessionId", sessionId)
        }.toString()
        val size = message.encodeToByteArray().size.toLong()
        pending[id] = Pending(method, reply)
        val refused = synchronized(sendLock) {
            when {
                !isOpen -> "the browser connection is closed"
                // OkHttp closes the whole socket when its send queue passes 16 MiB.
                socket.queueSize() + size > MAX_QUEUED_BYTES -> "message of $size bytes is too large to send"
                !socket.send(message) -> "the browser connection is closed"
                else -> null
            }
        }
        // fail() may have emptied the map between the put and the check.
        if (refused != null || !isOpen) {
            pending.remove(id)
            reply.completeExceptionally(CdpException("$method: ${refused ?: "the browser connection is closed"}"))
        }
        return reply
    }

    private fun receive(text: String) {
        val message = runCatching { Json.parseToJsonElement(text).jsonObject }.getOrNull() ?: return
        val id = message["id"]?.jsonPrimitive?.int
        if (id != null) {
            val request = pending.remove(id) ?: return
            val error = message["error"]?.jsonObject
            if (error != null) {
                val detail = error["message"]?.jsonPrimitive?.content ?: "unknown error"
                request.reply.completeExceptionally(CdpException("${request.method}: $detail"))
            } else {
                request.reply.complete(message["result"]?.jsonObject ?: EMPTY)
            }
            return
        }
        val event = CdpEvent(
            method = message["method"]?.jsonPrimitive?.content ?: return,
            params = message["params"]?.jsonObject ?: EMPTY,
            sessionId = message["sessionId"]?.jsonPrimitive?.content,
        )
        for (subscription in subscriptions) {
            if (subscription.sessionId != event.sessionId) continue
            // A throwing listener must not take the connection down with it.
            runCatching { subscription.listener(event) }
                .onFailure { System.err.println("CDP listener for ${event.method} failed: $it") }
        }
    }

    private fun fail(reason: String) {
        isOpen = false
        opened.completeExceptionally(CdpException(reason))
        for (id in pending.keys.toList()) {
            val request = pending.remove(id) ?: continue
            request.reply.completeExceptionally(CdpException("${request.method}: $reason"))
        }
    }

    companion object {
        private val EMPTY = JsonObject(emptyMap())
        private const val MAX_QUEUED_BYTES = 15L * 1024 * 1024
        private const val CONNECT_TIMEOUT_SECONDS = 10L

        fun connect(webSocketUrl: String): CdpConnection {
            val connection = CdpConnection(webSocketUrl)
            try {
                connection.opened.get(CONNECT_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (e: Exception) {
                connection.close()
                throw CdpException("Cannot connect to the browser: ${e.cause?.message ?: e.message ?: "timed out"}")
            }
            return connection
        }
    }
}
