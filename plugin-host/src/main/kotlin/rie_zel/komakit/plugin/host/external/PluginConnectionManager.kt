package rie_zel.komakit.plugin.host.external

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.RemoteException
import android.os.SystemClock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import logcat.LogPriority
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.ipc.IKomaKitPluginService
import rie_zel.komakit.plugin.api.ipc.IPluginCallback
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.ipc.PluginJson
import rie_zel.komakit.plugin.api.ipc.PluginMethods
import rie_zel.komakit.plugin.api.ipc.PluginTransport
import rie_zel.komakit.plugin.api.ipc.WireResult
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.host.PluginEntry
import rie_zel.komakit.plugin.host.PluginOrigin
import tachiyomi.core.common.util.system.logcat
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/**
 * Binds external plugin services lazily and hands out one [PluginTransport] per plugin.
 *
 * @param onCrashLoop called when a plugin's process died too often in a short time.
 * @param onConnected called once after each fresh, version-checked binding with its raw transport.
 */
class PluginConnectionManager(
    private val context: Context,
    private val scope: CoroutineScope,
    private val onCrashLoop: (pluginId: String) -> Unit,
    private val onConnected: suspend (PluginEntry, PluginTransport) -> Unit = { _, _ -> },
) {
    private val connections = ConcurrentHashMap<String, Connection>()
    private val deaths = ConcurrentHashMap<String, ArrayDeque<Long>>()
    private val connectLock = Mutex()
    private var idleJob: Job? = null

    fun isConnected(id: String): Boolean = connections[id]?.isAlive == true

    /** The transport of an existing live binding, without binding or checking trust. */
    fun connectedTransport(id: String): PluginTransport? = connections[id]?.takeIf { it.isAlive }?.transport

    /** Returns the live transport of [entry], binding first when needed. Callers check trust beforehand. */
    suspend fun transport(entry: PluginEntry): PluginTransport {
        connectedTransport(entry.id)?.let { return it }
        val fresh: Pair<Connection?, PluginTransport> = connectLock.withLock {
            connectedTransport(entry.id)?.let { return@withLock null to it }
            disconnect(entry.id)
            val connection = connect(entry)
            connections[entry.id] = connection
            ensureIdleChecker()
            connection to connection.transport
        }
        val (connection, transport) = fresh
        if (connection != null) {
            try {
                onConnected(entry, transport)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                logcat(LogPriority.WARN, e) { "Plugin ${entry.id} connect hook failed" }
            }
        }
        return transport
    }

    fun disconnect(id: String) {
        connections.remove(id)?.close(PluginException.Disconnected())
    }

    fun disconnectAll() {
        connections.keys.toList().forEach(::disconnect)
    }

    private suspend fun connect(entry: PluginEntry): Connection {
        val origin = entry.origin as? PluginOrigin.External
            ?: throw PluginException.Incompatible("Not an external plugin")
        val connected = CompletableDeferred<IBinder>()
        var connection: Connection? = null
        val serviceConnection = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName, service: IBinder) {
                connected.complete(service)
            }

            override fun onServiceDisconnected(name: ComponentName) {
                if (connected.isCompleted) connection?.let(::handleLost) else connected.completeExceptionally(PluginException.Disconnected())
            }

            override fun onBindingDied(name: ComponentName) {
                if (connected.isCompleted) connection?.let(::handleLost) else connected.completeExceptionally(PluginException.Disconnected())
            }

            override fun onNullBinding(name: ComponentName) {
                connected.completeExceptionally(PluginException.Incompatible("Service returned no binder"))
            }
        }
        val intent = Intent(PluginContract.ACTION_BIND).setClassName(origin.packageName, origin.serviceClass)
        val bound = try {
            context.bindService(intent, serviceConnection, Context.BIND_AUTO_CREATE)
        } catch (_: SecurityException) {
            false
        }
        if (!bound) {
            unbindQuietly(serviceConnection)
            throw PluginException.Incompatible("Cannot bind ${origin.serviceClass}")
        }
        try {
            val binder = try {
                withTimeout(BIND_TIMEOUT) { connected.await() }
            } catch (_: TimeoutCancellationException) {
                throw PluginException.Timeout("bind")
            }
            val service = IKomaKitPluginService.Stub.asInterface(binder)
            withContext(Dispatchers.IO) { verify(entry, service) }
            val created = Connection(entry.id, binder, service, serviceConnection)
            try {
                binder.linkToDeath(created, 0)
            } catch (e: RemoteException) {
                throw PluginException.Disconnected(e)
            }
            connection = created
            return created
        } catch (e: Throwable) {
            unbindQuietly(serviceConnection)
            throw e
        }
    }

    private fun verify(entry: PluginEntry, service: IKomaKitPluginService) {
        val version = try {
            service.apiVersion()
        } catch (e: RemoteException) {
            throw PluginException.Disconnected(e)
        }
        if (version !in PluginContract.MIN_SUPPORTED_API_VERSION..PluginContract.API_VERSION) {
            throw PluginException.Incompatible("Plugin speaks API version $version")
        }
        // The manifest meta-data is what the user trusted; a mismatch is only worth a log line.
        try {
            val described = PluginJson.decodeFromString<PluginDescriptor>(service.describe())
            if (described.capabilities != entry.descriptor.capabilities) {
                logcat(LogPriority.WARN) {
                    "Plugin ${entry.id} describes ${described.capabilities}, manifest says ${entry.descriptor.capabilities}"
                }
            }
        } catch (e: RemoteException) {
            throw PluginException.Disconnected(e)
        } catch (e: IllegalArgumentException) {
            logcat(LogPriority.WARN, e) { "Plugin ${entry.id} returned an unreadable descriptor" }
        }
    }

    private fun handleLost(connection: Connection) {
        if (!connections.remove(connection.id, connection)) return
        connection.close(PluginException.Disconnected())
        val now = SystemClock.elapsedRealtime()
        val times = deaths.getOrPut(connection.id) { ArrayDeque() }
        val crashLoop = synchronized(times) {
            times.addLast(now)
            times.removeAll { now - it > CRASH_WINDOW.inWholeMilliseconds }
            times.size > MAX_DEATHS
        }
        if (crashLoop) {
            logcat(LogPriority.ERROR) { "Plugin ${connection.id} keeps dying, giving up for this session" }
            onCrashLoop(connection.id)
        }
    }

    private fun ensureIdleChecker() {
        if (idleJob?.isActive == true) return
        idleJob = scope.launch {
            while (isActive) {
                delay(IDLE_CHECK_INTERVAL)
                val now = SystemClock.elapsedRealtime()
                connections.values
                    .filter { it.transport.isIdle(now) }
                    .forEach { disconnect(it.id) }
            }
        }
    }

    private fun unbindQuietly(serviceConnection: ServiceConnection) {
        try {
            context.unbindService(serviceConnection)
        } catch (_: IllegalArgumentException) {
            // Was not bound.
        }
    }

    private inner class Connection(
        val id: String,
        private val binder: IBinder,
        service: IKomaKitPluginService,
        private val serviceConnection: ServiceConnection,
    ) : IBinder.DeathRecipient {
        val transport = BinderPluginTransport(service, scope)

        val isAlive: Boolean get() = binder.isBinderAlive && !transport.isClosed

        override fun binderDied() = handleLost(this)

        fun close(reason: PluginException) {
            try {
                binder.unlinkToDeath(this, 0)
            } catch (_: NoSuchElementException) {
                // Already unlinked or died.
            }
            transport.close(reason)
            unbindQuietly(serviceConnection)
        }
    }

    companion object {
        private val BIND_TIMEOUT = 5.seconds
        private val IDLE_TIMEOUT = 2.minutes
        private val IDLE_CHECK_INTERVAL = 30.seconds
        private val CRASH_WINDOW = 1.minutes
        private const val MAX_DEATHS = 3
        private const val MAX_PAYLOAD_BYTES = 64L * 1024 * 1024

        private fun timeoutFor(method: String): Duration = when (method) {
            PluginMethods.OVERLAY_PROCESS_PAGE -> 60.seconds
            PluginMethods.TRANSLATION_TRANSLATE -> 30.seconds
            else -> 10.seconds
        }

        private fun ParcelFileDescriptor.closeQuietly() {
            try {
                close()
            } catch (_: IOException) {
            }
        }
    }

    /** Talks to one bound service; the call is `oneway`, so timeouts never block a binder thread. */
    private class BinderPluginTransport(
        private val service: IKomaKitPluginService,
        private val scope: CoroutineScope,
    ) : PluginTransport {
        private val pending = ConcurrentHashMap<String, CompletableDeferred<WireResult>>()

        @Volatile
        private var lastUsed = SystemClock.elapsedRealtime()

        @Volatile
        var isClosed = false
            private set

        fun isIdle(now: Long): Boolean = pending.isEmpty() && now - lastUsed > IDLE_TIMEOUT.inWholeMilliseconds

        fun close(reason: PluginException) {
            isClosed = true
            pending.values.forEach { it.completeExceptionally(reason) }
        }

        override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
            if (isClosed) throw PluginException.Disconnected()
            lastUsed = SystemClock.elapsedRealtime()
            val callId = UUID.randomUUID().toString()
            val result = CompletableDeferred<WireResult>()
            pending[callId] = result
            var writer: Job? = null
            try {
                return withTimeout(timeoutFor(method)) {
                    var inputPfd: ParcelFileDescriptor? = null
                    if (input != null) {
                        val (readSide, writeSide) = ParcelFileDescriptor.createPipe().let { it[0] to it[1] }
                        inputPfd = readSide
                        writer = scope.launch(Dispatchers.IO) { pump(input, writeSide) }
                    }
                    try {
                        service.call(callId, method, argsJson, inputPfd, callback(result))
                    } catch (e: RemoteException) {
                        throw PluginException.Disconnected(e)
                    } finally {
                        // The transaction has copied the descriptor; our read end is not needed.
                        inputPfd?.closeQuietly()
                    }
                    result.await()
                }
            } catch (e: TimeoutCancellationException) {
                cancelRemote(callId)
                throw PluginException.Timeout(method)
            } catch (e: CancellationException) {
                cancelRemote(callId)
                throw e
            } finally {
                pending.remove(callId)
                writer?.cancel()
                lastUsed = SystemClock.elapsedRealtime()
            }
        }

        private fun pump(input: PageImage, writeSide: ParcelFileDescriptor) {
            try {
                ParcelFileDescriptor.AutoCloseOutputStream(writeSide).use { out ->
                    input.open().use { it.copyTo(out) }
                }
            } catch (_: IOException) {
                // The plugin stopped reading, or gave up.
            }
        }

        private fun callback(result: CompletableDeferred<WireResult>) = object : IPluginCallback.Stub() {
            override fun onSuccess(resultJson: String, payload: ParcelFileDescriptor?) {
                if (payload == null) {
                    result.complete(WireResult(resultJson))
                    return
                }
                // Read off the binder thread; the writer on the plugin side is blocked until we do.
                scope.launch(Dispatchers.IO) {
                    try {
                        result.complete(WireResult(resultJson, readPayload(payload)))
                    } catch (e: PluginException) {
                        result.completeExceptionally(e)
                    } catch (e: IOException) {
                        result.completeExceptionally(PluginException.Remote(PluginErrors.INTERNAL, e.message))
                    }
                }
            }

            override fun onError(code: Int, message: String?) {
                result.completeExceptionally(PluginException.Remote(code, message))
            }
        }

        private fun readPayload(payload: ParcelFileDescriptor): ByteArray =
            ParcelFileDescriptor.AutoCloseInputStream(payload).use { stream ->
                val out = ByteArrayOutputStream()
                val buffer = ByteArray(64 * 1024)
                var total = 0L
                while (true) {
                    val read = stream.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > MAX_PAYLOAD_BYTES) {
                        throw PluginException.Remote(PluginErrors.INTERNAL, "payload too large")
                    }
                    out.write(buffer, 0, read)
                }
                out.toByteArray()
            }

        private fun cancelRemote(callId: String) {
            try {
                service.cancel(callId)
            } catch (_: RemoteException) {
                // Already gone.
            }
        }
    }
}
