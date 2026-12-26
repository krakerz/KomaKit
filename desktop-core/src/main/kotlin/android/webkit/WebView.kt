@file:Suppress("unused")

package android.webkit

import android.content.Context
import android.content.pm.PackageInfo
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import rie_zel.komakit.desktop.browser.PageInterface
import rie_zel.komakit.desktop.browser.PageRequest
import rie_zel.komakit.desktop.browser.PageResponse
import rie_zel.komakit.desktop.browser.PageSettings
import rie_zel.komakit.desktop.browser.WebViewPage
import rie_zel.komakit.desktop.browser.WebViewPageListener
import rie_zel.komakit.desktop.browser.WebViewPages
import rie_zel.komakit.desktop.browser.interfaceMethods
import rie_zel.komakit.desktop.browser.invokeInterface
import java.net.URLDecoder
import java.util.Collections

/**
 * A page in the invisible browser. Callbacks arrive on the main looper, except `shouldInterceptRequest` and
 * JavaScript interface methods, which have threads of their own.
 */
open class WebView(context: Context) : ViewGroup(context) {
    internal val javascriptInterfaces: MutableMap<String, Any> = Collections.synchronizedMap(LinkedHashMap())
    private val main = Handler(Looper.getMainLooper())
    private val pageLock = Any()
    private var page: WebViewPage? = null

    @Volatile
    private var destroyed = false

    @Volatile
    private var viewClient = WebViewClient()

    @Volatile
    private var chromeClient: WebChromeClient? = null

    open val settings: WebSettings = WebSettings()

    open fun getWebViewClient(): WebViewClient = viewClient

    open fun setWebViewClient(client: WebViewClient?) {
        viewClient = client ?: WebViewClient()
    }

    open fun getWebChromeClient(): WebChromeClient? = chromeClient

    open fun setWebChromeClient(client: WebChromeClient?) {
        chromeClient = client
    }

    /** The page sees it from the next load on. */
    open fun addJavascriptInterface(obj: Any, name: String) {
        javascriptInterfaces[name] = obj
    }

    open fun setBackgroundColor(color: Int) {}

    open fun loadUrl(url: String): Unit = loadUrl(url, emptyMap())

    open fun loadUrl(url: String, additionalHttpHeaders: Map<String, String>) {
        if (url.startsWith("javascript:", ignoreCase = true)) {
            val script = url.substring("javascript:".length)
            val decoded = runCatching { URLDecoder.decode(script.replace("+", "%2B"), Charsets.UTF_8) }
            evaluateJavascript(decoded.getOrDefault(script), null)
        } else {
            load(url) { it.load(url, additionalHttpHeaders.toMap(), pageSettings()) }
        }
    }

    open fun loadDataWithBaseURL(
        baseUrl: String?,
        data: String,
        mimeType: String?,
        encoding: String?,
        historyUrl: String?,
    ) = load(baseUrl ?: "about:blank") { it.loadData(baseUrl, data, mimeType, pageSettings()) }

    open fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
        val target = if (settings.javaScriptEnabled) openPage() else null
        if (target == null) {
            deliver { resultCallback?.onReceiveValue("null") }
        } else {
            target.evaluate(script) { result -> deliver { resultCallback?.onReceiveValue(result) } }
        }
    }

    open fun postVisualStateCallback(requestId: Long, callback: VisualStateCallback) {
        val target = openPage()
        if (target == null) {
            deliver { callback.onComplete(requestId) }
        } else {
            target.evaluate("0") { deliver { callback.onComplete(requestId) } }
        }
    }

    open fun stopLoading() {
        synchronized(pageLock) { page }?.stopLoading()
    }

    open fun destroy() {
        destroyed = true
        synchronized(pageLock) { page.also { page = null } }?.close()
    }

    private fun load(url: String, start: (WebViewPage) -> Unit) {
        val target = openPage()
        if (target != null) {
            start(target)
        } else {
            Events().failed(url, -1, "No browser is available for WebViews")
        }
    }

    /** Null after [destroy] and where nothing is installed. A page that was closed for being idle is replaced. */
    private fun openPage(): WebViewPage? = synchronized(pageLock) {
        if (destroyed) return null
        page?.takeIf { !it.isClosed } ?: pages?.takeIf { !it.isClosed }?.open(Events())?.also { page = it }
    }

    private fun pageSettings() = PageSettings(
        userAgent = settings.customUserAgent,
        javaScript = settings.javaScriptEnabled,
        blockImages = settings.blockNetworkImage,
        interfaces = synchronized(javascriptInterfaces) {
            javascriptInterfaces.map { (name, target) ->
                PageInterface(name, interfaceMethods(target).mapTo(LinkedHashSet()) { it.name })
            }
        },
    )

    private fun deliver(block: () -> Unit) {
        main.post { if (!destroyed) block() }
    }

    private inner class Events : WebViewPageListener {
        override fun started(url: String) = deliver {
            viewClient.onPageStarted(this@WebView, url, null)
            if (!destroyed) chromeClient?.onProgressChanged(this@WebView, 10)
        }

        override fun finished(url: String) = deliver {
            chromeClient?.onProgressChanged(this@WebView, 100)
            if (!destroyed) viewClient.onPageFinished(this@WebView, url)
        }

        override fun failed(url: String, code: Int, description: String) = deliver {
            val request = Request(url, "GET", emptyMap(), isForMainFrame = true)
            viewClient.onReceivedError(this@WebView, request, WebResourceError(code, description))
        }

        override fun console(level: String, message: String, source: String, line: Int) = deliver {
            val messageLevel = when (level) {
                "error", "assert" -> ConsoleMessage.MessageLevel.ERROR
                "warning" -> ConsoleMessage.MessageLevel.WARNING
                "debug" -> ConsoleMessage.MessageLevel.DEBUG
                else -> ConsoleMessage.MessageLevel.LOG
            }
            chromeClient?.onConsoleMessage(ConsoleMessage(message, source, line, messageLevel))
        }

        override fun crashed() = deliver {
            viewClient.onRenderProcessGone(this@WebView, RenderProcessGoneDetail(crashed = true))
        }

        override fun intercept(request: PageRequest): PageResponse? {
            if (destroyed) return null
            deliver { viewClient.onLoadResource(this@WebView, request.url) }
            val response = viewClient.shouldInterceptRequest(
                this@WebView,
                Request(request.url, request.method, request.headers, request.isMainFrame),
            ) ?: return null
            val headers = response.responseHeaders.orEmpty().toMutableMap()
            val type = response.mimeType
            if (!type.isNullOrBlank()) {
                headers.keys.removeAll { it.equals("Content-Type", ignoreCase = true) }
                val encoding = response.encoding
                headers["Content-Type"] = if (encoding.isNullOrBlank()) type else "$type; charset=$encoding"
            }
            val status = if (response.statusCode == 0) 200 else response.statusCode
            return PageResponse(status, response.reasonPhrase, headers, response.data)
        }

        override fun callInterface(name: String, method: String, args: JsonArray): JsonElement? {
            check(!destroyed) { "The WebView is destroyed" }
            val target = javascriptInterfaces[name] ?: throw NoSuchElementException("No interface $name")
            return invokeInterface(target, method, args)
        }
    }

    private class Request(
        address: String,
        override val method: String,
        override val requestHeaders: Map<String, String>,
        override val isForMainFrame: Boolean,
    ) : WebResourceRequest {
        override val url: Uri = Uri.parse(address)
    }

    abstract class VisualStateCallback {
        abstract fun onComplete(requestId: Long)
    }

    companion object {
        @Volatile
        private var pages: WebViewPages? = null

        internal fun install(pages: WebViewPages) {
            this.pages = pages
            CookieManager.beforeRead = pages::pullCookies
            WebSettings.defaultUserAgentProvider = { pages.userAgent ?: NetworkHelper.DEFAULT_USER_AGENT }
        }

        @JvmStatic
        fun getWebViewClassLoader(): ClassLoader = WebView::class.java.classLoader

        @JvmStatic
        fun getCurrentWebViewPackage(): PackageInfo? = null
    }
}
