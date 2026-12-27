@file:Suppress("unused")

package android.webkit

import android.content.Context
import android.content.pm.PackageInfo
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.ViewGroup
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import org.chromium.support_lib_glue.OriginMatchedHeader
import org.chromium.support_lib_glue.SupportLibReflectionUtil
import org.chromium.support_lib_glue.WebViewProfiles
import rie_zel.komakit.desktop.browser.PageEventScript
import rie_zel.komakit.desktop.browser.PageInterface
import rie_zel.komakit.desktop.browser.PageMessageListener
import rie_zel.komakit.desktop.browser.PageRequest
import rie_zel.komakit.desktop.browser.PageResponse
import rie_zel.komakit.desktop.browser.PageSettings
import rie_zel.komakit.desktop.browser.TouchPoint
import rie_zel.komakit.desktop.browser.WebViewPage
import rie_zel.komakit.desktop.browser.WebViewPageListener
import rie_zel.komakit.desktop.browser.WebViewPages
import rie_zel.komakit.desktop.browser.interfaceMethods
import rie_zel.komakit.desktop.browser.invokeInterface
import java.lang.reflect.InvocationHandler
import java.net.URLDecoder
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/**
 * A page in the invisible browser. Callbacks arrive on the main looper, except `shouldInterceptRequest` and
 * JavaScript interface methods, which have threads of their own.
 */
open class WebView(context: Context) : ViewGroup(context) {
    internal data class EventScriptRecord(
        val id: Long,
        val script: String,
        val allowedOriginRules: List<String>,
        val event: Int,
        val worldName: String,
    )

    internal data class MessageListenerRecord(
        val id: Long,
        val jsObjectName: String,
        val allowedOriginRules: List<String>,
        val listener: InvocationHandler,
        val worldName: String,
    )

    internal val javascriptInterfaces: MutableMap<String, Any> = Collections.synchronizedMap(LinkedHashMap())
    private val supportIds = AtomicLong(1)
    private val nextWorldId = AtomicInteger(1)
    private val worldIds = ConcurrentHashMap<String, Int>()
    private val eventScripts: MutableList<EventScriptRecord> = Collections.synchronizedList(mutableListOf())
    private val messageListeners: MutableList<MessageListenerRecord> = Collections.synchronizedList(mutableListOf())

    @Volatile
    internal var audioMuted: Boolean = false

    @Volatile
    internal var profileName: String = WebViewProfiles.DEFAULT_PROFILE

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

    internal fun getJavaScriptWorldId(worldName: String): Int =
        if (worldName.isEmpty()) 0 else worldIds.computeIfAbsent(worldName) { nextWorldId.getAndIncrement() }

    internal fun addEventScript(
        script: String,
        allowedOriginRules: Array<String>,
        event: Int,
        worldName: String,
    ): Long {
        val id = supportIds.getAndIncrement()
        eventScripts.add(EventScriptRecord(id, script, allowedOriginRules.toList(), event, worldName))
        return id
    }

    internal fun removeEventScript(id: Long) {
        synchronized(eventScripts) {
            eventScripts.removeAll { it.id == id }
        }
    }

    internal fun addWebMessageListener(
        jsObjectName: String,
        allowedOriginRules: Array<String>,
        listener: InvocationHandler,
        worldName: String,
    ) {
        val id = supportIds.getAndIncrement()
        synchronized(messageListeners) {
            messageListeners.removeAll { it.jsObjectName == jsObjectName && it.worldName == worldName }
            messageListeners.add(
                MessageListenerRecord(id, jsObjectName, allowedOriginRules.toList(), listener, worldName),
            )
        }
    }

    internal fun removeWebMessageListener(jsObjectName: String) {
        synchronized(messageListeners) {
            messageListeners.removeAll { it.jsObjectName == jsObjectName }
        }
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

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val type = when (event.getActionMasked()) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> "touchStart"
            MotionEvent.ACTION_MOVE -> "touchMove"
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> "touchEnd"
            MotionEvent.ACTION_CANCEL -> "touchCancel"
            else -> return false
        }
        val points = if (type == "touchEnd" || type == "touchCancel") {
            emptyList()
        } else {
            List(event.getPointerCount()) { i ->
                TouchPoint(
                    x = event.getX(i),
                    y = event.getY(i),
                    id = event.getPointerId(i),
                    pressure = event.getPressure(i),
                )
            }
        }
        val target = openPage() ?: return false
        target.dispatchTouchEvent(type, points, getWidth(), getHeight())
        return true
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
        userAgentMetadata = settings.userAgentMetadataSnapshot(),
        javaScript = settings.javaScriptEnabled,
        blockImages = settings.blockNetworkImage,
        interfaces = synchronized(javascriptInterfaces) {
            javascriptInterfaces.map { (name, target) ->
                PageInterface(name, interfaceMethods(target).mapTo(LinkedHashSet()) { it.name })
            }
        },
        messageListeners = synchronized(messageListeners) {
            messageListeners.map { PageMessageListener(it.id, it.jsObjectName, it.allowedOriginRules, it.worldName) }
        },
        eventScripts = synchronized(eventScripts) {
            eventScripts.map { PageEventScript(it.id, it.script, it.allowedOriginRules, it.event, it.worldName) }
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

        override fun originHeaders(): List<OriginMatchedHeader> = WebViewProfiles.headersFor(profileName)

        override fun onWebMessage(
            listenerId: Long,
            data: String?,
            arrayBuffer: ByteArray?,
            sourceOrigin: String,
            isMainFrame: Boolean,
            reply: (script: String, onComplete: (result: String?, error: String?) -> Unit) -> Unit,
        ) {
            val record = synchronized(messageListeners) { messageListeners.firstOrNull { it.id == listenerId } }
                ?: return
            val originUri = Uri.parse(sourceOrigin.ifEmpty { "null" })
            val replyProxy = SupportLibReflectionUtil.createJsReplyProxy(::deliver, reply)
            deliver {
                runCatching {
                    SupportLibReflectionUtil.invokeOnPostMessage(
                        record.listener,
                        this@WebView,
                        data,
                        arrayBuffer,
                        originUri,
                        isMainFrame,
                        replyProxy,
                    )
                }.onFailure { System.err.println("WebView: onPostMessage failed: $it") }
            }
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
