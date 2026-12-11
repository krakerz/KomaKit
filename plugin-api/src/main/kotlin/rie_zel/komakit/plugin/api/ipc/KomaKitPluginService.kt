
package rie_zel.komakit.plugin.api.ipc

import android.app.Service
import android.content.Intent
import android.os.Binder
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.RemoteException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.SerializationException
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.model.PageImage
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap

/**
 * Base class for the service of an external plugin APK; see [PluginContract] for the manifest entry.
 */
abstract class KomaKitPluginService : Service() {

    abstract fun createPlugin(): KomaKitPlugin

    /** By default only KomaKit's own package ids may call; override to tighten or relax. */
    open fun isCallerAllowed(uid: Int): Boolean =
        packageManager.getPackagesForUid(uid)?.any { it in PluginContract.HOST_PACKAGES } == true

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val runningCalls = ConcurrentHashMap<String, Job>()
    private val dispatcher by lazy { PluginCallDispatcher(createPlugin()) }

    private val binder = object : IKomaKitPluginService.Stub() {
        override fun apiVersion(): Int = PluginContract.API_VERSION

        override fun describe(): String = dispatcher.describeJson()

        override fun call(
            callId: String,
            method: String,
            argsJson: String,
            input: ParcelFileDescriptor?,
            callback: IPluginCallback,
        ) {
            if (!isCallerAllowed(Binder.getCallingUid())) {
                input?.closeQuietly()
                callback.safely { onError(PluginErrors.FORBIDDEN, "Caller is not allowed") }
                return
            }
            val job = scope.launch { runCall(method, argsJson, input, callback) }
            runningCalls[callId] = job
            job.invokeOnCompletion { runningCalls.remove(callId) }
        }

        override fun cancel(callId: String) {
            runningCalls.remove(callId)?.cancel()
        }
    }

    override fun onBind(intent: Intent?): IBinder = binder

    override fun onDestroy() {
        scope.cancel()
        runningCalls.clear()
        super.onDestroy()
    }

    private suspend fun runCall(
        method: String,
        argsJson: String,
        input: ParcelFileDescriptor?,
        callback: IPluginCallback,
    ) {
        try {
            val image = input?.let { PipePageImage(it) }
            val result = dispatcher.dispatch(method, argsJson, image)
            val payload = result.payload
            if (payload == null) {
                callback.safely { onSuccess(result.json, null) }
            } else {
                sendWithPayload(result.json, payload, callback)
            }
        } catch (e: CancellationException) {
            callback.safely { onError(PluginErrors.CANCELLED, "Cancelled") }
            throw e
        } catch (e: Exception) {
            val code = when (e) {
                is PluginException.NotSupported -> PluginErrors.NOT_SUPPORTED
                is SerializationException, is IllegalArgumentException -> PluginErrors.BAD_ARGS
                else -> PluginErrors.INTERNAL
            }
            callback.safely { onError(code, e.message ?: e::class.java.simpleName) }
        } finally {
            input?.closeQuietly()
        }
    }

    /** The pipe buffer is small, so a writer coroutine feeds it while the host reads. */
    private suspend fun sendWithPayload(json: String, payload: ByteArray, callback: IPluginCallback) {
        val (readSide, writeSide) = ParcelFileDescriptor.createPipe().let { it[0] to it[1] }
        try {
            coroutineScope {
                launch(Dispatchers.IO) {
                    try {
                        ParcelFileDescriptor.AutoCloseOutputStream(writeSide).use { it.write(payload) }
                    } catch (_: IOException) {
                        // Host closed its end (died or gave up).
                    }
                }
                callback.safely { onSuccess(json, readSide) }
                // Our copy is no longer needed once the transaction has been sent.
                readSide.closeQuietly()
            }
        } finally {
            readSide.closeQuietly()
            writeSide.closeQuietly()
        }
    }

    private inline fun IPluginCallback.safely(block: IPluginCallback.() -> Unit) {
        try {
            block()
        } catch (_: RemoteException) {
            // Host died; nothing to report to.
        }
    }

    private fun ParcelFileDescriptor.closeQuietly() {
        try {
            close()
        } catch (_: IOException) {
        }
    }

    private class PipePageImage(private val pfd: ParcelFileDescriptor) : PageImage {
        override val mimeType: String? = null

        override fun open(): InputStream = ParcelFileDescriptor.AutoCloseInputStream(pfd)
    }
}
