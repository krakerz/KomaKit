@file:Suppress("unused")

package android.webkit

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

        /** Fetches what open WebViews changed. */
        @Volatile
        internal var beforeRead: () -> Unit = {}

        @JvmStatic
        fun getInstance(): CookieManager = instance

        fun install(manager: CookieManager) {
            instance = PullingCookieManager(manager)
        }
    }
}

private class PullingCookieManager(private val stored: CookieManager) : CookieManager() {
    override fun setAcceptCookie(accept: Boolean) = stored.setAcceptCookie(accept)
    override fun acceptCookie(): Boolean = stored.acceptCookie()
    override fun setCookie(url: String, value: String?) = stored.setCookie(url, value)
    override fun getCookie(url: String): String? {
        beforeRead()
        return stored.getCookie(url)
    }
    override fun removeAllCookies(callback: ValueCallback<Boolean>?) = stored.removeAllCookies(callback)
    override fun flush() = stored.flush()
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
