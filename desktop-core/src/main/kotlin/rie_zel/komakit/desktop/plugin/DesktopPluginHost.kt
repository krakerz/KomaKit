package rie_zel.komakit.desktop.plugin

import android.app.Service
import android.content.DesktopContext
import android.content.Intent
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.ParcelFileDescriptor
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.ApkValidationException
import rie_zel.komakit.desktop.apk.DexConverter
import rie_zel.komakit.desktop.extension.ChildFirstUrlClassLoader
import java.io.File
import java.util.UUID

data class PluginCallResponse(
    val resultJson: String,
    val payloadBytes: ByteArray?,
)

class PluginCallException(val code: Int, message: String) : RuntimeException("Plugin error ($code): $message")

/**
 * Loads a KomaKit plugin APK and talks to its exported Service via in-process Binder/Parcel AIDL/JSON shims.
 * Keeps plugin-api classes isolated child-first so differing API versions do not collide with the host.
 */
class LoadedPlugin(
    val metadata: ApkMetadata,
    val serviceName: String,
    val service: Service,
    val binder: IBinder,
    val classLoader: ClassLoader,
    val dexCacheHit: Boolean,
    val loadTimeMs: Long,
) {
    fun apiVersion(): Int {
        val data = Parcel.obtain()
        val reply = Parcel.obtain()
        return try {
            data.writeInterfaceToken(SERVICE_DESCRIPTOR)
            check(binder.transact(TRANSACTION_API_VERSION, data, reply, 0)) {
                "Plugin binder rejected apiVersion()"
            }
            reply.readException()
            reply.readInt()
        } finally {
            data.recycle()
            reply.recycle()
        }
    }

    fun describeJson(): String {
        val data = Parcel.obtain()
        val reply = Parcel.obtain()
        return try {
            data.writeInterfaceToken(SERVICE_DESCRIPTOR)
            check(binder.transact(TRANSACTION_DESCRIBE, data, reply, 0)) {
                "Plugin binder rejected describe()"
            }
            reply.readException()
            reply.readString().orEmpty()
        } finally {
            data.recycle()
            reply.recycle()
        }
    }

    suspend fun call(
        method: String,
        argsJson: String,
        inputFile: File? = null,
        callId: String = UUID.randomUUID().toString(),
    ): PluginCallResponse = withContext(Dispatchers.IO) {
        val deferred = CompletableDeferred<PluginCallResponse>()
        val callbackBinder = object : Binder(CALLBACK_DESCRIPTOR) {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                return when (code) {
                    TRANSACTION_ON_SUCCESS -> {
                        data.enforceInterface(CALLBACK_DESCRIPTOR)
                        val resultJson = data.readString().orEmpty()
                        val pfd = data.readTypedObject(ParcelFileDescriptor.CREATOR)
                        val bytes = pfd?.use { ParcelFileDescriptor.AutoCloseInputStream(it).readBytes() }
                        deferred.complete(PluginCallResponse(resultJson, bytes))
                        true
                    }
                    TRANSACTION_ON_ERROR -> {
                        data.enforceInterface(CALLBACK_DESCRIPTOR)
                        val errCode = data.readInt()
                        val errMsg = data.readString().orEmpty()
                        deferred.completeExceptionally(PluginCallException(errCode, errMsg))
                        true
                    }
                    else -> super.onTransact(code, data, reply, flags)
                }
            }
        }

        val inputPfd = inputFile?.let { ParcelFileDescriptor.open(it, ParcelFileDescriptor.MODE_READ_ONLY) }
        val data = Parcel.obtain()
        try {
            data.writeInterfaceToken(SERVICE_DESCRIPTOR)
            data.writeString(callId)
            data.writeString(method)
            data.writeString(argsJson)
            data.writeTypedObject(inputPfd, 0)
            data.writeStrongBinder(callbackBinder)
            binder.transact(TRANSACTION_CALL, data, null, IBinder.FLAG_ONEWAY)
        } finally {
            data.recycle()
        }

        try {
            deferred.await()
        } catch (t: kotlinx.coroutines.CancellationException) {
            cancel(callId)
            throw t
        } finally {
            runCatching { inputPfd?.close() }
        }
    }

    fun cancel(callId: String) {
        val data = Parcel.obtain()
        try {
            data.writeInterfaceToken(SERVICE_DESCRIPTOR)
            data.writeString(callId)
            binder.transact(TRANSACTION_CANCEL, data, null, IBinder.FLAG_ONEWAY)
        } finally {
            data.recycle()
        }
    }

    fun close() {
        runCatching { service.onDestroy() }
        runCatching { (classLoader as? ChildFirstUrlClassLoader)?.close() }
    }

    companion object {
        const val ACTION_BIND = "rie_zel.komakit.plugin.BIND"
        const val SERVICE_DESCRIPTOR = "rie_zel.komakit.plugin.api.ipc.IKomaKitPluginService"
        const val CALLBACK_DESCRIPTOR = "rie_zel.komakit.plugin.api.ipc.IPluginCallback"

        const val TRANSACTION_API_VERSION = IBinder.FIRST_CALL_TRANSACTION + 0
        const val TRANSACTION_DESCRIBE = IBinder.FIRST_CALL_TRANSACTION + 1
        const val TRANSACTION_CALL = IBinder.FIRST_CALL_TRANSACTION + 2
        const val TRANSACTION_CANCEL = IBinder.FIRST_CALL_TRANSACTION + 3

        const val TRANSACTION_ON_SUCCESS = IBinder.FIRST_CALL_TRANSACTION + 0
        const val TRANSACTION_ON_ERROR = IBinder.FIRST_CALL_TRANSACTION + 1
    }
}

class DesktopPluginLoader(
    private val dexConverter: DexConverter,
    private val dataDir: File,
) {
    fun load(apkFile: File, parentClassLoader: ClassLoader = javaClass.classLoader): LoadedPlugin {
        val startMs = System.currentTimeMillis()
        val meta = ApkParser.parse(apkFile)
        val serviceMeta = meta.services.firstOrNull {
            it.exported && it.intentActions.contains(LoadedPlugin.ACTION_BIND)
        } ?: throw ApkValidationException(
            "No exported service with action ${LoadedPlugin.ACTION_BIND} found in ${meta.packageName}",
        )

        val (jarFile, cacheHit) = dexConverter.convert(apkFile, meta.sha256)
        val classLoader = ChildFirstUrlClassLoader(
            urls = arrayOf(jarFile.toURI().toURL()),
            parent = parentClassLoader,
            parentFirstPrefixes = ChildFirstUrlClassLoader.PLUGIN_PARENT_FIRST_PREFIXES,
        )

        val serviceClass = Class.forName(serviceMeta.name, true, classLoader)
        val service = serviceClass.getDeclaredConstructor().newInstance() as Service
        val pluginCtx = DesktopContext(
            pkgName = meta.packageName,
            baseDir = pluginDataDir(meta.packageName).apply { mkdirs() },
            customClassLoader = classLoader,
        )
        service.attachForDesktop(pluginCtx)
        service.onCreate()
        val binder = service.onBind(Intent(LoadedPlugin.ACTION_BIND))
            ?: throw ApkValidationException("Plugin service ${serviceMeta.name} returned null binder")

        return LoadedPlugin(
            metadata = meta,
            serviceName = serviceMeta.name,
            service = service,
            binder = binder,
            classLoader = classLoader,
            dexCacheHit = cacheHit,
            loadTimeMs = System.currentTimeMillis() - startMs,
        )
    }

    private fun pluginDataDir(packageName: String): File {
        val dir = File(dataDir, packageName)
        if (!ApkParser.isValidPackageName(packageName) ||
            !dir.canonicalPath.startsWith(dataDir.canonicalPath + File.separator)
        ) {
            throw ApkValidationException("Invalid plugin package name: $packageName")
        }
        return dir
    }
}
