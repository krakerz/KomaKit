package rie_zel.komakit.desktop

import android.app.Application
import android.content.DesktopContext
import android.webkit.WebView
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.source.model.Page
import exh.pref.DelegateSourcePreferences
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.protobuf.ProtoBuf
import okhttp3.Request
import rie_zel.komakit.desktop.apk.ApkInstaller
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.DexConverter
import rie_zel.komakit.desktop.browser.BrowserHost
import rie_zel.komakit.desktop.browser.BrowserSessions
import rie_zel.komakit.desktop.browser.WebViewPages
import rie_zel.komakit.desktop.extension.DesktopExtensionLoader
import rie_zel.komakit.desktop.extension.LoadedExtension
import rie_zel.komakit.desktop.local.LocalSource
import rie_zel.komakit.desktop.network.Challenge
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.network.saveTo
import rie_zel.komakit.desktop.plugin.DesktopPluginLoader
import rie_zel.komakit.desktop.plugin.DesktopPluginManager
import rie_zel.komakit.plugin.api.PluginContract
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addSingleton
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference
import eu.kanade.tachiyomi.source.online.HttpSource as OnlineHttpSource

/**
 * Shared pure-JVM runtime container for KomaKit Desktop (used by both CLI and Compose GUI).
 */
class DesktopRuntime(
    val homeDir: File = defaultHomeDir(),
    val browserHost: BrowserHost = BrowserHost(homeDir),
) {
    val installer = ApkInstaller(homeDir)
    val dexConverter = DexConverter(File(homeDir, "dex-cache"))
    val hostContext = DesktopContext(baseDir = File(homeDir, "host"))

    /** The last challenge since this was cleared: some extensions swallow the exception. */
    val lastChallenge = AtomicReference<Challenge?>()
    val networkHelper = NetworkHelper(hostContext, onChallenge = lastChallenge::set)
    val browserSessions = BrowserSessions(browserHost, networkHelper.cookieStore)
    private val webViewPages = WebViewPages(browserHost, networkHelper.cookieStore)
    val extLoader = DesktopExtensionLoader(dexConverter, allowNsfw = true)
    val pluginLoader = DesktopPluginLoader(dexConverter, File(homeDir, "plugins"))
    val pluginManager = DesktopPluginManager(
        homeDir = homeDir,
        pluginLoader = pluginLoader,
        networkClient = networkHelper.client,
    )
    val libraryStore = DesktopLibraryStore(homeDir)
    val coverCacheDir = File(homeDir, "cover-cache").apply { mkdirs() }
    val localSource = LocalSource(homeDir)

    private val loadedExtensions = ConcurrentHashMap<String, LoadedExtension>()

    init {
        homeDir.mkdirs()
        System.setProperty(PluginContract.SYSTEM_PROPERTY_PLATFORM, "desktop")
        // PDFBox would write its font list to the user's home.
        System.setProperty("pdfbox.fontcache", hostContext.getCacheDir().path)
        WebView.install(webViewPages)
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
        Injekt.addSingleton<ProtoBuf>(ProtoBuf)
    }

    fun getOrLoadExtension(apkFile: File): LoadedExtension {
        val key = apkFile.absolutePath
        loadedExtensions[key]?.let { return it }
        return extLoader.load(apkFile).also { loadedExtensions[key] = it }
    }

    /** Forgets [loaded] and closes its class loader. */
    fun dropExtension(loaded: LoadedExtension) {
        loadedExtensions.values.removeIf { it === loaded }
        loaded.close()
    }

    /**
     * Downloads an image into the cover cache and returns the file. For a [page] the source makes the request, because
     * many sites check headers that only the extension knows. Other images are requested with the source's client and
     * headers, or without a source with the host's client.
     */
    suspend fun fetchImage(
        url: String,
        source: Any? = null,
        cacheKey: String = url,
        maxBytes: Long = MAX_IMAGE_BYTES,
        page: Page? = null,
    ): File = withContext(Dispatchers.IO) {
        val cacheFile = File(coverCacheDir, ApkParser.sha256Hex(cacheKey.toByteArray()))
        if (cacheFile.isFile && cacheFile.length() > 0L) {
            return@withContext cacheFile
        }
        val httpSource = source as? OnlineHttpSource
        val response = if (httpSource != null && page != null) {
            if (page.imageUrl.isNullOrBlank()) page.imageUrl = httpSource.getImageUrl(page)
            httpSource.getImage(page)
        } else {
            val request = Request.Builder().url(url)
            httpSource?.headers?.let { request.headers(it) }
            (httpSource?.client ?: networkHelper.client).newCall(request.build()).execute()
        }
        response.use { resp ->
            if (!resp.isSuccessful) {
                error("Image request failed: HTTP ${resp.code} for $url")
            }
            resp.body.saveTo(cacheFile, maxBytes)
        }
        cacheFile
    }

    fun clearCoverCache(): Long {
        var removed = 0L
        coverCacheDir.listFiles()?.forEach { file ->
            val size = file.length()
            if (file.isFile && file.delete()) removed += size
        }
        removed += pluginManager.clearPayloadCacheDir()
        return removed
    }

    fun close() {
        runCatching { pluginManager.close() }
        browserSessions.close()
        webViewPages.close()
        browserHost.close()
        loadedExtensions.values.forEach { it.close() }
        loadedExtensions.clear()
        networkHelper.client.dispatcher.executorService.shutdown()
        networkHelper.client.connectionPool.evictAll()
        // Windows can't delete the folder while the cache's journal is open.
        networkHelper.client.cache?.close()
    }

    companion object {
        const val MAX_IMAGE_BYTES = 50L * 1024 * 1024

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
