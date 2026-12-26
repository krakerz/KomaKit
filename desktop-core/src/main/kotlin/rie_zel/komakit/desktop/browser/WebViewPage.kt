package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import rie_zel.komakit.desktop.network.CLEARANCE_COOKIES
import java.io.Closeable
import java.io.InputStream
import java.util.Base64
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutionException
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

class PageRequest(val url: String, val method: String, val headers: Map<String, String>, val isMainFrame: Boolean)

/** [body] is read and closed by the page. */
class PageResponse(val status: Int, val reason: String?, val headers: Map<String, String>, val body: InputStream?)

data class PageSettings(
    /** Null for the browser's own. */
    val userAgent: String? = null,
    val javaScript: Boolean = true,
    val blockImages: Boolean = false,
    /** Used from the next document on. */
    val interfaces: List<PageInterface> = emptyList(),
)

/**
 * The events of a page, in order and on its worker thread, which must not be blocked. [intercept] and
 * [callInterface] have threads of their own and may take their time.
 */
interface WebViewPageListener {
    fun started(url: String)
    fun finished(url: String)
    fun failed(url: String, code: Int, description: String)
    fun console(level: String, message: String, source: String, line: Int)
    fun crashed()
    fun intercept(request: PageRequest): PageResponse?

    /** Null for a method without a result. */
    fun callInterface(name: String, method: String, args: JsonArray): JsonElement?
}

/** One invisible page. No method waits for the browser. After [close] the listener hears nothing more. */
class WebViewPage internal constructor(
    private val pages: WebViewPages,
    private val listener: WebViewPageListener,
) : Closeable {
    private class Link(
        val lease: BrowserHost.Lease,
        val context: PageContext,
        val targetId: String,
        val sessionId: String,
    ) {
        val browser get() = lease.browser
        val cdp get() = lease.browser.cdp
    }

    /** What the browser was last told. */
    private data class Applied(val userAgent: String = "", val javaScript: Boolean = true, val script: String? = null)

    /** What a load adds to the request for its document, taken once. */
    private class Pending(val url: HttpUrl, val headers: Map<String, String>, val document: PageResponse?)

    /** How a paused request goes on. */
    private sealed interface Answer {
        class Fulfil(val response: PageResponse) : Answer
        class Fail(val reason: String) : Answer
        class Continue(val headers: Map<String, String>? = null) : Answer
    }

    private val bridgePath = newBridgePath()
    private val worker = threads("webview-page", 1)

    /** Interface calls come one at a time, as on Android, and never wait for an intercept. */
    private val calls = threads("webview-bridge", 1)
    private val intercepts = threads("webview-intercept", MAX_INTERCEPTS)
    private val subscriptions = ConcurrentHashMap<String, Closeable>()
    private val pending = AtomicReference<Pending?>()
    private val closing = AtomicBoolean()

    @Volatile
    private var link: Link? = null

    @Volatile
    private var settings = PageSettings()

    @Volatile
    private var applied = Applied()

    @Volatile
    private var lastActivity = System.nanoTime()

    // Only used on the worker.
    private var scriptId: String? = null
    private var loads = 0
    private var currentUrl = BLANK
    private var ownNavigation = false
    private var errorPage = false

    val isClosed: Boolean get() = closing.get()

    /** Also while it is closing and may still have cookies to hand over. */
    internal val isConnected: Boolean get() = link != null

    fun load(url: String, headers: Map<String, String>, settings: PageSettings) = command(url) {
        val target = url.toHttpUrlOrNull()
        val allowed = target != null || url == BLANK || url.startsWith("data:", ignoreCase = true)
        if (!allowed) {
            fail(url, ERROR_UNSUPPORTED_SCHEME, "The address can't be opened in a WebView")
            return@command
        }
        val referrer = headers.entries.firstOrNull { it.key.equals("Referer", ignoreCase = true) }?.value
        val others = headers.filterKeys { !it.equals("Referer", ignoreCase = true) }
        navigate(url, settings, referrer, target?.let { Pending(it, others, document = null) })
    }

    /** Shows [data] as the document at [baseUrl], with that address's origin and cookies. */
    fun loadData(baseUrl: String?, data: String, mimeType: String?, settings: PageSettings) = command(baseUrl ?: BLANK) {
        val url = baseUrl?.toHttpUrlOrNull() ?: NO_BASE.toHttpUrlOrNull()!!
        val type = mimeType?.takeIf { it.isNotBlank() } ?: "text/html"
        val document = PageResponse(
            status = 200,
            reason = null,
            headers = mapOf("Content-Type" to "${type.substringBefore(';')}; charset=utf-8"),
            body = data.byteInputStream(),
        )
        navigate(url.toString(), settings, referrer = null, Pending(url, emptyMap(), document))
    }

    /** [onResult] gets the value as JSON, or `null` where there is none. */
    fun evaluate(script: String, onResult: (String) -> Unit) = command(onError = { onResult("null") }) {
        val link = connect()
        val params = buildJsonObject {
            put("expression", script)
            put("returnByValue", true)
        }
        // Not waited for: it doesn't return while the page waits for an interface method.
        link.cdp.send("Runtime.evaluate", params, link.sessionId).whenComplete { reply, _ ->
            post {
                exchangeCookies { pull(it) }
                if (!isClosed) onResult(resultJson(reply))
            }
        }
    }

    fun stopLoading() = command {
        loads++
        pending.set(null)
        link?.run { cdp.send("Page.stopLoading", sessionId = sessionId) }
    }

    override fun close() {
        if (!closing.compareAndSet(false, true)) return
        post {
            val link = link
            if (link != null) {
                if (link.browser.isAlive) exchangeCookies { pull(it) }
                release(link)
            }
            pages.remove(this)
        }
        listOf(worker, calls, intercepts).forEach { it.shutdown() }
    }

    internal fun awaitClosed(nanos: Long) {
        worker.awaitTermination(nanos, TimeUnit.NANOSECONDS)
    }

    /** Called every second. */
    internal fun check(idleTimeout: Duration) {
        if (isClosed) return
        val link = link
        if (link != null && !link.browser.isAlive) {
            post { crash() }
        } else if (System.nanoTime() - lastActivity > idleTimeout.inWholeNanoseconds) {
            System.err.println("WebView: closed a page that was not used for $idleTimeout")
            close()
        }
    }

    /** Throws if the cookies can't be read. */
    internal fun pullCookies() {
        val link = link ?: return
        link.context.pull(userAgentOf(link))
    }

    // Commands, on the worker.

    private fun navigate(url: String, settings: PageSettings, referrer: String?, next: Pending?) {
        this.settings = settings
        val load = ++loads
        val link = connect()
        apply(link, settings, next?.url)
        exchangeCookies { push(it) }
        pending.set(next)
        ownNavigation = true
        val params = buildJsonObject {
            put("url", next?.url?.toString() ?: url)
            if (referrer != null) {
                put("referrer", referrer)
                put("referrerPolicy", "unsafeUrl")
            }
        }
        link.cdp.send("Page.navigate", params, link.sessionId).whenComplete { reply, error ->
            post {
                // A dead browser is noticed by check().
                if (load != loads || !link.browser.isAlive) return@post
                val reason = error?.let { it.message ?: it.toString() } ?: reply.text("errorText") ?: return@post
                // Aborted: a download, an empty answer or a newer navigation.
                if (reason != "net::ERR_ABORTED") fail(url, errorCode(reason), reason)
            }
        }
    }

    /** Opens the page in the browser, once. */
    private fun connect(): Link {
        link?.let { return it }
        if (isClosed) throw CdpException("The WebView is closed")
        val lease = pages.acquire()
        var targetId: String? = null
        try {
            val cdp = lease.browser.cdp
            val context = pages.contextIn(lease.browser)
            targetId = cdp.call(
                "Target.createTarget",
                buildJsonObject {
                    put("url", BLANK)
                    put("browserContextId", context.id)
                },
            ).getValue("targetId").jsonPrimitive.content
            val session = cdp.call(
                "Target.attachToTarget",
                buildJsonObject {
                    put("targetId", targetId)
                    put("flatten", true)
                },
            ).getValue("sessionId").jsonPrimitive.content
            val opened = Link(lease, context, targetId, session)
            link = opened
            subscribe(opened, session)
            await(setUp(opened, session))
            return opened
        } catch (e: Exception) {
            link = null
            dropSubscriptions()
            targetId?.let { lease.browser.cdp.send("Target.closeTarget", buildJsonObject { put("targetId", it) }) }
            lease.close()
            throw e
        }
    }

    private fun release(link: Link) {
        this.link = null
        dropSubscriptions()
        try {
            if (link.browser.isAlive) {
                runCatching {
                    link.cdp.call(
                        "Target.closeTarget",
                        buildJsonObject { put("targetId", link.targetId) },
                        timeout = CLOSE_TARGET_TIMEOUT,
                    )
                }
            }
        } finally {
            link.lease.close()
        }
    }

    private fun dropSubscriptions() {
        subscriptions.values.forEach { it.close() }
        subscriptions.clear()
    }

    private fun crash() {
        val link = link ?: return
        if (!closing.compareAndSet(false, true)) return
        listener.crashed()
        release(link)
        pages.remove(this)
        listOf(worker, calls, intercepts).forEach { it.shutdown() }
    }

    /** What a new document needs to know. Waits for the browser only if something changed. */
    private fun apply(link: Link, settings: PageSettings, url: HttpUrl?) {
        // A clearance cookie is only valid with the User-Agent it was issued to.
        val clearance = url?.let { target ->
            pages.cookies.snapshot().firstOrNull {
                it.name in CLEARANCE_COOKIES && it.userAgent != null && it.toOkHttpCookie().matches(target)
            }?.userAgent
        }
        val userAgent = (clearance ?: settings.userAgent).takeIf { it != link.browser.userAgent }.orEmpty()
        val script = settings.interfaces.takeIf { it.isNotEmpty() }?.let { bridgeScript(it, bridgePath) }
        val next = Applied(userAgent, settings.javaScript, script)
        val last = applied
        if (next == last) return
        applied = next
        val replies = mutableListOf<CompletableFuture<JsonObject>>()
        if (next.userAgent != last.userAgent) replies += sendUserAgent(link, link.sessionId, next.userAgent)
        if (next.javaScript != last.javaScript) replies += sendJavaScript(link, link.sessionId, next.javaScript)
        if (next.script != last.script) {
            scriptId?.let { id ->
                replies += link.cdp.send(
                    "Page.removeScriptToEvaluateOnNewDocument",
                    buildJsonObject { put("identifier", id) },
                    link.sessionId,
                )
            }
            scriptId = null
            if (script != null) {
                val added = sendScript(link, link.sessionId, script)
                await(replies + added)
                scriptId = added.getNow(null)?.text("identifier")
                return
            }
        }
        await(replies)
    }

    private fun sendUserAgent(link: Link, session: String, userAgent: String) =
        link.cdp.send("Emulation.setUserAgentOverride", buildJsonObject { put("userAgent", userAgent) }, session)

    private fun sendJavaScript(link: Link, session: String, enabled: Boolean) =
        link.cdp.send("Emulation.setScriptExecutionDisabled", buildJsonObject { put("value", !enabled) }, session)

    private fun sendScript(link: Link, session: String, script: String) =
        link.cdp.send("Page.addScriptToEvaluateOnNewDocument", buildJsonObject { put("source", script) }, session)

    /** The commands every page and cross-site frame starts with. Doesn't wait. */
    private fun setUp(link: Link, session: String): List<CompletableFuture<JsonObject>> {
        fun send(method: String, build: JsonObjectBuilder.() -> Unit = {}) =
            link.cdp.send(method, buildJsonObject(build), session)
        return listOf(
            sendFetch(link, session),
            send("Page.enable"),
            send("Runtime.enable"),
            send("Page.setBypassCSP") { put("enabled", true) },
            send("Target.setAutoAttach") {
                put("autoAttach", true)
                put("waitForDebuggerOnStart", true)
                put("flatten", true)
            },
        )
    }

    private fun sendFetch(link: Link, session: String) = link.cdp.send(
        "Fetch.enable",
        buildJsonObject { putJsonArray("patterns") { addJsonObject { put("urlPattern", "*") } } },
        session,
    )

    /** A refused command shows here; a page that is too busy to answer is not waited for long. */
    private fun await(replies: List<CompletableFuture<JsonObject>>) {
        try {
            CompletableFuture.allOf(*replies.toTypedArray()).get(REPLY_WAIT_SECONDS, TimeUnit.SECONDS)
        } catch (e: ExecutionException) {
            throw CdpException(e.cause?.message ?: "The browser refused a command")
        } catch (_: TimeoutException) {
            System.err.println("WebView: the page is busy, going on without waiting for it")
        }
    }

    private fun userAgentOf(link: Link) = applied.userAgent.ifEmpty { link.browser.userAgent }

    /** A failure is only logged: the page works without, and the store keeps what it has. */
    private fun exchangeCookies(exchange: PageContext.(userAgent: String) -> Unit) {
        val link = link ?: return
        try {
            link.context.exchange(userAgentOf(link))
        } catch (e: Exception) {
            if (link.browser.isAlive) System.err.println("WebView: could not exchange cookies: ${e.message}")
        }
    }

    private fun fail(url: String, code: Int, description: String) {
        if (isClosed) return
        listener.started(url)
        listener.failed(url, code, description)
        listener.finished(url)
    }

    // Events, on the socket's reader thread: nothing here may block.

    private fun subscribe(link: Link, session: String) {
        subscriptions[session] = link.cdp.onEvent(session) { onEvent(link, session, it) }
    }

    private fun onEvent(link: Link, session: String, event: CdpEvent) {
        lastActivity = System.nanoTime()
        val params = event.params
        when (event.method) {
            "Fetch.requestPaused" -> onPaused(link, session, params)
            "Target.attachedToTarget" -> onAttached(link, params)
            "Target.detachedFromTarget" -> params.text("sessionId")?.let { subscriptions.remove(it)?.close() }
            "Page.javascriptDialogOpening" -> link.cdp.send(
                "Page.handleJavaScriptDialog",
                // Refusing to leave a page would stop the navigation.
                buildJsonObject { put("accept", params.text("type") == "beforeunload") },
                session,
            )
            "Inspector.targetCrashed" -> if (session == link.sessionId) post { crash() }
            "Page.frameNavigated" -> if (session == link.sessionId) post { onNavigated(params) }
            "Page.loadEventFired" -> if (session == link.sessionId) post { onLoaded() }
            "Runtime.consoleAPICalled" -> post { onConsole(params) }
            "Runtime.exceptionThrown" -> post { onException(params) }
        }
    }

    private fun onAttached(link: Link, params: JsonObject) {
        val session = params.text("sessionId") ?: return
        subscribe(link, session)
        if (params["targetInfo"]?.jsonObject?.text("type") == "iframe") {
            setUp(link, session)
            val state = applied
            if (state.userAgent.isNotEmpty()) sendUserAgent(link, session, state.userAgent)
            if (!state.javaScript) sendJavaScript(link, session, enabled = false)
            state.script?.let { sendScript(link, session, it) }
        } else {
            // Workers that have it get their requests checked too.
            sendFetch(link, session)
        }
        link.cdp.send("Runtime.runIfWaitingForDebugger", sessionId = session)
    }

    private fun onNavigated(params: JsonObject) {
        val frame = params["frame"]?.jsonObject ?: return
        if (frame["parentId"] != null || isClosed) return
        val own = ownNavigation
        ownNavigation = false
        val unreachable = frame.text("unreachableUrl")
        errorPage = unreachable != null
        if (unreachable != null) {
            // For a load of ours the reply to Page.navigate has the reason.
            if (!own) fail(unreachable, ERROR_UNKNOWN, "net::ERR_FAILED")
            return
        }
        val url = frame.text("url").orEmpty() + frame.text("urlFragment").orEmpty()
        currentUrl = if (url == NO_BASE) BLANK else url
        listener.started(currentUrl)
    }

    private fun onLoaded() {
        if (errorPage) return
        exchangeCookies { pull(it) }
        if (!isClosed) listener.finished(currentUrl)
    }

    private fun onConsole(params: JsonObject) {
        if (isClosed) return
        val message = params["args"]?.jsonArray.orEmpty().joinToString(" ") { argument ->
            val value = argument.jsonObject
            (value["value"] as? JsonPrimitive)?.content
                ?: value.text("unserializableValue") ?: value.text("description") ?: value.text("type").orEmpty()
        }
        val frame = params["stackTrace"]?.jsonObject?.get("callFrames")?.jsonArray?.firstOrNull()?.jsonObject
        listener.console(params.text("type").orEmpty(), message, frame?.text("url").orEmpty(), frame.line())
    }

    private fun onException(params: JsonObject) {
        if (isClosed) return
        val details = params["exceptionDetails"]?.jsonObject ?: return
        val description = details["exception"]?.jsonObject?.text("description")?.lineSequence()?.first()
        val message = listOfNotNull(details.text("text"), description).joinToString(" ")
        listener.console("error", message, details.text("url").orEmpty(), details.line())
    }

    // Paused requests. Each gets exactly one answer, or the page would wait for ever.

    private fun onPaused(link: Link, session: String, params: JsonObject) {
        val id = params.text("requestId") ?: return
        val isCall = params["request"]?.jsonObject?.text("url")?.toHttpUrlOrNull()?.encodedPath == bridgePath
        val task = Runnable {
            val answer = try {
                if (isCall) answerCall(params) else decide(link, params)
            } catch (e: Throwable) {
                System.err.println("WebView: handling a request failed: $e")
                Answer.Fail("Failed")
            }
            answer(link, session, id, answer)
        }
        try {
            (if (isCall) calls else intercepts).execute(task)
        } catch (_: RejectedExecutionException) {
            answer(link, session, id, Answer.Fail("Aborted"))
        }
    }

    /** The only place that answers. An answer that can't be sent or is refused becomes a failure. */
    private fun answer(link: Link, session: String, id: String, answer: Answer) {
        val reply = try {
            val (method, params) = message(id, answer)
            link.cdp.send(method, params, session)
        } catch (e: Throwable) {
            CompletableFuture.failedFuture(e)
        }
        reply.whenComplete { _, error ->
            if (error == null || answer is Answer.Fail) return@whenComplete
            // Also when the page has given up the request meanwhile; then this one is refused as well.
            val (method, params) = message(id, Answer.Fail("Failed"))
            link.cdp.send(method, params, session)
        }
    }

    private fun message(id: String, answer: Answer): Pair<String, JsonObject> = when (answer) {
        is Answer.Continue -> "Fetch.continueRequest" to buildJsonObject {
            put("requestId", id)
            answer.headers?.let { putHeaders("headers", it) }
        }
        is Answer.Fail -> failure(id, answer.reason)
        is Answer.Fulfil -> {
            val response = answer.response
            val body = response.body?.use { it.readNBytes(MAX_BODY + 1) } ?: ByteArray(0)
            if (body.size > MAX_BODY) {
                System.err.println("WebView: an intercepted response is larger than $MAX_BODY bytes")
                failure(id, "Failed")
            } else {
                "Fetch.fulfillRequest" to buildJsonObject {
                    put("requestId", id)
                    put("responseCode", response.status)
                    response.reason?.takeIf { it.isNotBlank() }?.let { put("responsePhrase", it) }
                    putHeaders("responseHeaders", response.headers)
                    put("body", Base64.getEncoder().encodeToString(body))
                }
            }
        }
    }

    private fun failure(id: String, reason: String) = "Fetch.failRequest" to buildJsonObject {
        put("requestId", id)
        put("errorReason", reason)
    }

    private fun JsonObjectBuilder.putHeaders(key: String, headers: Map<String, String>) = putJsonArray(key) {
        for ((name, value) in headers) {
            addJsonObject {
                put("name", name)
                put("value", value)
            }
        }
    }

    private fun decide(link: Link, params: JsonObject): Answer {
        if (isClosed) return Answer.Fail("Aborted")
        val request = params.getValue("request").jsonObject
        val url = request.text("url").orEmpty()
        val parsed = url.toHttpUrlOrNull()
        val scheme = url.substringBefore(':').lowercase()
        // The browser's debugger must stay out of reach under every host name.
        if (scheme !in SCHEMES || (parsed != null && parsed.port == link.browser.debugPort)) {
            return Answer.Fail("BlockedByClient")
        }
        val headers = request["headers"]?.jsonObject.orEmpty().mapValues { it.value.jsonPrimitive.content }
        val type = params.text("resourceType")
        val mainFrame = type == "Document" && params.text("frameId") == link.targetId
        val redirected = params.text("redirectedRequestId") != null
        val load = if (mainFrame && !redirected && parsed != null) takePending(parsed) else null
        load?.document?.let { return Answer.Fulfil(it) }
        if (settings.blockImages && type == "Image" && parsed != null) return Answer.Fail("BlockedByClient")

        val sent = if (load == null || load.headers.isEmpty()) {
            headers
        } else {
            val replaced = load.headers.keys.map { it.lowercase() }
            headers.filterKeys { it.lowercase() !in replaced } + load.headers
        }
        if (!redirected) {
            val response = try {
                listener.intercept(PageRequest(url, request.text("method") ?: "GET", sent, mainFrame))
            } catch (e: Throwable) {
                System.err.println("WebView: shouldInterceptRequest failed for a request: $e")
                null
            }
            if (response != null) return Answer.Fulfil(response)
        }
        return Answer.Continue(sent.takeIf { it !== headers })
    }

    private fun takePending(url: HttpUrl): Pending? {
        val next = pending.get() ?: return null
        val same = next.url.newBuilder().fragment(null).build() == url.newBuilder().fragment(null).build()
        return next.takeIf { same && pending.compareAndSet(next, null) }
    }

    private fun answerCall(params: JsonObject): Answer {
        val request = params.getValue("request").jsonObject
        if (isClosed || request.text("method") != "POST") return Answer.Fail("Aborted")
        val answer = try {
            val call = Json.parseToJsonElement(postedText(request)).jsonObject
            exchangeCookies { pull(it) }
            val result = listener.callInterface(
                name = call.getValue("o").jsonPrimitive.content,
                method = call.getValue("m").jsonPrimitive.content,
                args = call.getValue("a").jsonArray,
            )
            buildJsonObject { if (result != null) put("v", result) }
        } catch (e: Throwable) {
            System.err.println("WebView: a JavaScript interface call failed: $e")
            buildJsonObject { put("e", 1) }
        }
        return Answer.Fulfil(
            PageResponse(
                status = 200,
                reason = null,
                headers = mapOf(
                    "Content-Type" to "application/json",
                    "Access-Control-Allow-Origin" to "*",
                    "Cache-Control" to "no-store",
                ),
                body = answer.toString().byteInputStream(),
            ),
        )
    }

    private fun postedText(request: JsonObject): String {
        val entries = request["postDataEntries"]?.jsonArray
            ?: return request.text("postData") ?: error("The browser left out the arguments")
        val bytes = entries.map { Base64.getDecoder().decode(it.jsonObject.text("bytes").orEmpty()) }
        return bytes.fold(ByteArray(0)) { all, part -> all + part }.decodeToString()
    }

    // Threads.

    /** Runs [block] on the worker. A failure is reported as one of the page, or to [onError]. */
    private fun command(url: String = BLANK, onError: (() -> Unit)? = null, block: () -> Unit) {
        lastActivity = System.nanoTime()
        post {
            if (isClosed) return@post
            try {
                block()
            } catch (e: Exception) {
                if (isClosed) return@post
                val message = e.message ?: e.toString()
                System.err.println("WebView: $message")
                if (onError != null) onError() else fail(url, ERROR_UNKNOWN, message)
            }
        }
    }

    private fun post(block: () -> Unit) {
        try {
            worker.execute {
                runCatching(block).onFailure { System.err.println("WebView: $it") }
            }
        } catch (_: RejectedExecutionException) {
            // The page is closed.
        }
    }

    private companion object {
        const val BLANK = "about:blank"

        /** Stands in for a missing base URL. */
        const val NO_BASE = "https://kk-local.invalid/"
        const val MAX_INTERCEPTS = 16
        const val MAX_BODY = 10 * 1024 * 1024
        const val REPLY_WAIT_SECONDS = 10L
        val CLOSE_TARGET_TIMEOUT = 2.seconds
        const val THREAD_IDLE_SECONDS = 10L
        val SCHEMES = setOf("http", "https", "data", "blob")

        // android.webkit.WebViewClient's codes.
        const val ERROR_UNKNOWN = -1
        const val ERROR_UNSUPPORTED_SCHEME = -10

        fun errorCode(reason: String): Int = when {
            "NAME_NOT_RESOLVED" in reason -> -2
            "TIMED_OUT" in reason -> -8
            "CONNECTION" in reason || "INTERNET_DISCONNECTED" in reason || "ADDRESS" in reason -> -6
            "TOO_MANY_REDIRECTS" in reason -> -9
            "SSL" in reason || "CERT" in reason -> -11
            "INVALID_URL" in reason || "invalid URL" in reason -> -12
            else -> ERROR_UNKNOWN
        }

        /** Daemon threads that end when there is nothing to do. */
        fun threads(name: String, count: Int) =
            ThreadPoolExecutor(count, count, THREAD_IDLE_SECONDS, TimeUnit.SECONDS, LinkedBlockingQueue()) { task ->
                Thread(task, name).apply { isDaemon = true }
            }.apply { allowCoreThreadTimeOut(true) }

        fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull

        /** CDP counts lines from 0. */
        fun JsonObject?.line(): Int = (this?.get("lineNumber") as? JsonPrimitive)?.intOrNull?.plus(1) ?: 0

        /** `<` is escaped as Android does it; some extensions undo that by hand. */
        fun resultJson(reply: JsonObject?): String {
            if (reply == null || reply["exceptionDetails"] != null) return "null"
            val value = reply["result"]?.jsonObject?.get("value") ?: return "null"
            return value.toString().replace("<", "\\u003C")
        }
    }
}
