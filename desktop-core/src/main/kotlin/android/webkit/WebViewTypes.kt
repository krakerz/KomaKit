@file:Suppress("unused")

package android.webkit

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import eu.kanade.tachiyomi.network.NetworkHelper
import java.io.InputStream

fun interface ValueCallback<T> {
    fun onReceiveValue(value: T)
}

@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class JavascriptInterface

open class WebSettings {
    /** Null for the default. */
    internal var customUserAgent: String? = null
        private set
    private var multipleWindows: Boolean = false

    @Volatile
    private var userAgentMetadata: Map<String, Any>? = null

    open var javaScriptEnabled: Boolean = false
    open var domStorageEnabled: Boolean = false
    open var blockNetworkImage: Boolean = false
    open var loadWithOverviewMode: Boolean = false
    open var useWideViewPort: Boolean = false
    open var mixedContentMode: Int = MIXED_CONTENT_NEVER_ALLOW
    open var javaScriptCanOpenWindowsAutomatically: Boolean = false

    open fun setSupportMultipleWindows(support: Boolean) {
        multipleWindows = support
    }

    open fun supportMultipleWindows(): Boolean = multipleWindows

    open fun getUserAgentString(): String = customUserAgent ?: defaultUserAgentProvider()

    /** Null or empty restores the default. */
    open fun setUserAgentString(ua: String?) {
        customUserAgent = ua?.takeIf { it.isNotEmpty() }
    }

    internal fun getUserAgentMetadataInternal(): MutableMap<String, Any> =
        userAgentMetadata?.let { copyMetadataMap(it) } ?: HashMap()

    internal fun setUserAgentMetadataInternal(map: Map<String, Any>?) {
        userAgentMetadata = map?.let { copyMetadataMap(it) }
    }

    internal fun userAgentMetadataSnapshot(): Map<String, Any>? = userAgentMetadata

    private fun copyMetadataMap(source: Map<String, Any>): MutableMap<String, Any> {
        val copy = HashMap<String, Any>(source.size)
        for ((k, v) in source) {
            copy[k] = copyMetadataValue(v)
        }
        return copy
    }

    @Suppress("UNCHECKED_CAST")
    private fun copyMetadataValue(value: Any): Any = when (value) {
        is Array<*> -> when {
            value.isArrayOf<String>() -> (value as Array<String>).copyOf()
            value.all { it is Array<*> && it.isArrayOf<String>() } ->
                Array(value.size) { i -> (value[i] as Array<String>).copyOf() }
            else -> value.copyOf()
        }
        is List<*> -> value.map { if (it != null) copyMetadataValue(it) else null }
        is Map<*, *> -> value.entries.associate { (k, v) -> k to (if (v != null) copyMetadataValue(v) else null) }
        else -> value
    }

    companion object {
        const val MIXED_CONTENT_ALWAYS_ALLOW = 0
        const val MIXED_CONTENT_NEVER_ALLOW = 1
        const val MIXED_CONTENT_COMPATIBILITY_MODE = 2

        @Volatile
        internal var defaultUserAgentProvider: () -> String = { NetworkHelper.DEFAULT_USER_AGENT }

        @JvmStatic
        fun getDefaultUserAgent(context: Context?): String = defaultUserAgentProvider()
    }
}

// Parameters are nullable so that an extension's `super` call never fails a null check.
open class WebViewClient {
    open fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {}
    open fun onPageFinished(view: WebView?, url: String?) {}
    open fun onLoadResource(view: WebView?, url: String?) {}
    open fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? = null
    open fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean = false
    open fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean = false
    open fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {}
    open fun onReceivedHttpError(
        view: WebView?,
        request: WebResourceRequest?,
        errorResponse: WebResourceResponse?,
    ) {}
    open fun onRenderProcessGone(view: WebView?, detail: RenderProcessGoneDetail?): Boolean = false
}

open class WebChromeClient {
    open fun onProgressChanged(view: WebView?, newProgress: Int) {}
    open fun onConsoleMessage(consoleMessage: ConsoleMessage?): Boolean = false
}

open class ConsoleMessage(
    private val message: String,
    private val sourceId: String,
    private val lineNumber: Int,
    private val level: MessageLevel,
) {
    enum class MessageLevel { TIP, LOG, WARNING, ERROR, DEBUG }

    open fun message(): String = message
    open fun sourceId(): String = sourceId
    open fun lineNumber(): Int = lineNumber
    open fun messageLevel(): MessageLevel = level
}

interface WebResourceRequest {
    val url: Uri
    val method: String
    val requestHeaders: Map<String, String>
    val isForMainFrame: Boolean
}

open class WebResourceResponse(
    open val mimeType: String?,
    open val encoding: String?,
    open val statusCode: Int,
    open val reasonPhrase: String?,
    open val responseHeaders: Map<String, String>?,
    open var data: InputStream?,
) {
    /** Leaves the status at 0 as Android does; it stands for a plain 200. */
    constructor(mimeType: String?, encoding: String?, data: InputStream?) : this(mimeType, encoding, 0, null, null, data)
}

open class WebResourceError(open val errorCode: Int, open val description: CharSequence)

open class RenderProcessGoneDetail(private val crashed: Boolean) {
    open fun didCrash(): Boolean = crashed
}

object URLUtil {
    private val validPrefixes = listOf("file:", "about:", "javascript:", "content:")

    @JvmStatic
    fun isValidUrl(url: String?): Boolean = url != null &&
        (
            validPrefixes.any { url.startsWith(it) } ||
                url.startsWith("http://", ignoreCase = true) ||
                url.startsWith("https://", ignoreCase = true)
            )
}
