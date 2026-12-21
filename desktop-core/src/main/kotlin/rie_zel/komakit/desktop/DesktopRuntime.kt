package rie_zel.komakit.desktop

import android.app.Application
import android.content.DesktopContext
import eu.kanade.tachiyomi.network.NetworkHelper
import exh.pref.DelegateSourcePreferences
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import okhttp3.Request
import rie_zel.komakit.desktop.apk.ApkInstaller
import rie_zel.komakit.desktop.apk.DexConverter
import rie_zel.komakit.desktop.extension.DesktopExtensionLoader
import rie_zel.komakit.desktop.extension.LoadedExtension
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.plugin.DesktopPluginLoader
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addSingleton
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import eu.kanade.tachiyomi.source.online.HttpSource as OnlineHttpSource

/**
 * Shared pure-JVM runtime container for KomaKit Desktop (used by both CLI and Compose GUI).
 */
class DesktopRuntime(
    val homeDir: File = defaultHomeDir(),
) {
    val installer = ApkInstaller(homeDir)
    val dexConverter = DexConverter(File(homeDir, "dex-cache"))
    val hostContext = DesktopContext(baseDir = File(homeDir, "host"))
    val networkHelper = NetworkHelper(hostContext)
    val extLoader = DesktopExtensionLoader(dexConverter, allowNsfw = true)
    val pluginLoader = DesktopPluginLoader(dexConverter, File(homeDir, "plugins"))
    val libraryStore = DesktopLibraryStore(homeDir)
    val coverCacheDir = File(homeDir, "cover-cache").apply { mkdirs() }

    private val loadedExtensions = ConcurrentHashMap<String, LoadedExtension>()

    init {
        homeDir.mkdirs()
        Injekt.addSingleton<Application>(Application().apply { attachForDesktop(hostContext) })
        Injekt.addSingleton<DelegateSourcePreferences>(DelegateSourcePreferences())
        Injekt.addSingleton<SharedCookieStore>(networkHelper.cookieStore)
        Injekt.addSingleton<NetworkHelper>(networkHelper)
        Injekt.addSingleton<Json>(
            Json {
                ignoreUnknownKeys = true
                explicitNulls = false
            },
        )
    }

    fun getOrLoadExtension(apkFile: File): LoadedExtension {
        val key = apkFile.absolutePath
        loadedExtensions[key]?.let { return it }
        return extLoader.load(apkFile).also { loadedExtensions[key] = it }
    }

    fun invalidateExtension(apkFile: File) {
        loadedExtensions.remove(apkFile.absolutePath)
    }

    /**
     * Fetches image bytes through the source's OkHttpClient (preserving headers/cookies),
     * falling back to the shared host client.
     */
    suspend fun fetchImageBytes(
        url: String,
        source: Any? = null,
        cacheKey: String? = null,
    ): ByteArray = withContext(Dispatchers.IO) {
        val cacheFile = cacheKey?.let { File(coverCacheDir, it.replace(Regex("[^a-zA-Z0-9._-]"), "_")) }
        if (cacheFile != null && cacheFile.isFile && cacheFile.length() > 0L) {
            return@withContext cacheFile.readBytes()
        }
        val httpSource = source as? OnlineHttpSource
        val client = httpSource?.client ?: networkHelper.client
        val reqBuilder = Request.Builder().url(url)
        httpSource?.headers?.let { reqBuilder.headers(it) }
        client.newCall(reqBuilder.build()).execute().use { resp ->
            if (!resp.isSuccessful) {
                error("Image request failed: HTTP ${resp.code} for $url")
            }
            val bytes = resp.body.bytes()
            if (cacheFile != null && bytes.isNotEmpty()) {
                runCatching { cacheFile.writeBytes(bytes) }
            }
            bytes
        }
    }

    fun clearCoverCache(): Long {
        var removed = 0L
        coverCacheDir.listFiles()?.forEach { file ->
            if (file.isFile) {
                removed += file.length()
                file.delete()
            }
        }
        return removed
    }

    fun close() {
        loadedExtensions.clear()
        networkHelper.client.dispatcher.executorService.shutdown()
        networkHelper.client.connectionPool.evictAll()
    }

    companion object {
        fun defaultHomeDir(): File {
            val os = System.getProperty("os.name").orEmpty().lowercase()
            return if (os.contains("win")) {
                val appData = System.getenv("APPDATA")?.takeIf { it.isNotBlank() }
                    ?: File(System.getProperty("user.home"), "AppData/Roaming").absolutePath
                File(appData, "KomaKit").apply { mkdirs() }
            } else {
                File(System.getProperty("user.home"), ".komakit-desktop").apply { mkdirs() }
            }
        }
    }
}
