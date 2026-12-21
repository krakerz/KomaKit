@file:Suppress("unused")

package android.webkit

import rie_zel.komakit.desktop.compat.compatUnsupported

/**
 * Singleton CookieManager bridged to desktop-core's shared persistent cookie store.
 */
abstract class CookieManager {
    abstract fun setAcceptCookie(accept: Boolean)
    abstract fun acceptCookie(): Boolean
    abstract fun setCookie(url: String, value: String?)
    abstract fun getCookie(url: String): String?
    abstract fun removeAllCookies(callback: ValueCallback<Boolean>?)
    abstract fun flush()

    companion object {
        @Volatile
        private var instance: CookieManager = InMemoryCookieManager()

        @JvmStatic
        fun getInstance(): CookieManager = instance

        fun install(manager: CookieManager) {
            instance = manager
        }
    }
}

private class InMemoryCookieManager : CookieManager() {
    private var accept = true
    private val map = linkedMapOf<String, String>()

    override fun setAcceptCookie(accept: Boolean) {
        this.accept = accept
    }
    override fun acceptCookie(): Boolean = accept
    override fun setCookie(url: String, value: String?) {
        if (value == null) map.remove(url) else map[url] = value
    }
    override fun getCookie(url: String): String? = map[url]
    override fun removeAllCookies(callback: ValueCallback<Boolean>?) {
        map.clear()
        callback?.onReceiveValue(true)
    }
    override fun flush() {}
}

fun interface ValueCallback<T> {
    fun onReceiveValue(value: T)
}

@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class JavascriptInterface

open class WebSettings {
    open var javaScriptEnabled: Boolean = false
    open var domStorageEnabled: Boolean = false
    open var userAgentString: String = ""
}

open class WebViewClient
open class WebChromeClient

open class WebView {
    open val settings: WebSettings = WebSettings()
    open fun loadUrl(url: String): Unit = compatUnsupported("WebView", "loadUrl($url)")
    open fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?): Unit =
        compatUnsupported("WebView", "evaluateJavascript")
    open fun addJavascriptInterface(obj: Any, name: String): Unit =
        compatUnsupported("WebView", "addJavascriptInterface($name)")
    open fun stopLoading(): Unit = compatUnsupported("WebView", "stopLoading")
    open fun destroy(): Unit = compatUnsupported("WebView", "destroy")
}
