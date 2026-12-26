package rie_zel.komakit.desktop.network

import android.webkit.CookieManager
import android.webkit.ValueCallback
import eu.kanade.tachiyomi.network.AndroidCookieJar
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import okhttp3.Cookie
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import rie_zel.komakit.desktop.moveOver
import java.io.File
import java.util.concurrent.ConcurrentHashMap

@Serializable
data class StoredCookie(
    val name: String,
    val value: String,
    val domain: String,
    val path: String = "/",
    val expiresAt: Long = Long.MAX_VALUE,
    val secure: Boolean = false,
    val httpOnly: Boolean = false,
    val hostOnly: Boolean = false,
    val sameSite: String? = null,
    /** For clearance cookies: the User-Agent they were issued to. They are only valid with it. */
    val userAgent: String? = null,
) {
    fun toOkHttpCookie(): Cookie {
        val b = Cookie.Builder()
            .name(name)
            .value(value)
            .path(path)
            .expiresAt(expiresAt)
        if (hostOnly) b.hostOnlyDomain(domain) else b.domain(domain)
        if (secure) b.secure()
        if (httpOnly) b.httpOnly()
        sameSite?.let { b.sameSite(it) }
        return b.build()
    }

    companion object {
        fun fromOkHttpCookie(c: Cookie): StoredCookie = StoredCookie(
            name = c.name,
            value = c.value,
            domain = c.domain,
            path = c.path,
            expiresAt = c.expiresAt,
            secure = c.secure,
            httpOnly = c.httpOnly,
            hostOnly = c.hostOnly,
            sameSite = c.sameSite,
        )
    }
}

/** Cookies that prove a passed browser check. */
val CLEARANCE_COOKIES = setOf("cf_clearance", "aws-waf-token")

/**
 * Persistent cookie store shared across OkHttp, the Android CookieManager shim, and the browser solver.
 */
class SharedCookieStore(private val storeFile: File? = null) : AndroidCookieJar() {
    private val json = Json {
        ignoreUnknownKeys = true
        prettyPrint = false
    }
    private val cookies = ConcurrentHashMap<String, MutableList<StoredCookie>>()

    init {
        load()
    }

    @Synchronized
    private fun load() {
        val f = storeFile ?: return
        if (!f.isFile) return
        val list = runCatching { json.decodeFromString<List<StoredCookie>>(f.readText()) }.getOrNull() ?: return
        val now = System.currentTimeMillis()
        for (c in list) {
            if (c.expiresAt <= now) continue
            cookies.computeIfAbsent(c.domain.lowercase()) { mutableListOf() }.add(c)
        }
    }

    @Synchronized
    fun persist() {
        val f = storeFile ?: return
        f.parentFile?.mkdirs()
        val now = System.currentTimeMillis()
        val all = cookies.values.flatten().filter { it.expiresAt > now }
        val tmp = File(f.parentFile, "${f.name}.tmp")
        tmp.writeText(json.encodeToString(all))
        tmp.moveOver(f)
    }

    @Synchronized
    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        if (cookies.isEmpty()) return
        for (c in cookies) {
            val sc = StoredCookie.fromOkHttpCookie(c)
            upsert(sc)
        }
        persist()
    }

    @Synchronized
    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        val now = System.currentTimeMillis()
        val result = mutableListOf<Cookie>()
        for ((_, list) in cookies) {
            list.removeAll { it.expiresAt <= now }
            for (sc in list) {
                val ok = sc.toOkHttpCookie()
                if (ok.matches(url)) result.add(ok)
            }
        }
        return result
    }

    @Synchronized
    fun setCookieString(urlString: String, cookieHeader: String) {
        val url = urlString.toHttpUrlOrNull() ?: return
        val parsed = Cookie.parse(url, cookieHeader) ?: return
        upsert(StoredCookie.fromOkHttpCookie(parsed))
        persist()
    }

    @Synchronized
    fun getCookieString(urlString: String): String? {
        val url = urlString.toHttpUrlOrNull() ?: return null
        val matched = loadForRequest(url)
        if (matched.isEmpty()) return null
        return matched.joinToString("; ") { "${it.name}=${it.value}" }
    }

    @Synchronized
    fun clear() {
        cookies.clear()
        persist()
    }

    /** Every cookie that has not expired. */
    @Synchronized
    fun snapshot(): List<StoredCookie> {
        val now = System.currentTimeMillis()
        return cookies.values.flatten().filter { it.expiresAt > now }
    }

    /** Applies what changed elsewhere. An entry of [removed] only goes if it is still stored unchanged. */
    @Synchronized
    fun merge(changed: List<StoredCookie>, removed: List<StoredCookie> = emptyList()) {
        for (sc in removed) cookies[sc.domain.lowercase()]?.remove(sc)
        for (sc in changed) upsert(sc)
        persist()
    }

    /** Drops the clearance cookies that would be sent to [url]. */
    @Synchronized
    fun removeClearance(url: HttpUrl) {
        for (list in cookies.values) {
            list.removeAll { it.name in CLEARANCE_COOKIES && it.toOkHttpCookie().matches(url) }
        }
        persist()
    }

    /** The User-Agent of a stored clearance cookie for [url] that [cookieHeader] carries. */
    @Synchronized
    fun clearanceUserAgent(url: HttpUrl, cookieHeader: String): String? {
        val sent = cookieHeader.split(';').mapTo(HashSet()) { it.trim() }
        return snapshot().firstOrNull {
            it.userAgent != null &&
                it.name in CLEARANCE_COOKIES &&
                "${it.name}=${it.value}" in sent &&
                it.toOkHttpCookie().matches(url)
        }?.userAgent
    }

    private fun upsert(sc: StoredCookie) {
        val key = sc.domain.lowercase()
        val list = cookies.computeIfAbsent(key) { mutableListOf() }
        fun replaces(old: StoredCookie) =
            old.name == sc.name && old.path == sc.path && old.domain.equals(sc.domain, ignoreCase = true)
        // A site may refresh a clearance cookie over HTTP; it stays bound to the same User-Agent.
        val userAgent = sc.userAgent ?: list.firstOrNull { it.name in CLEARANCE_COOKIES && replaces(it) }?.userAgent
        list.removeAll(::replaces)
        if (sc.expiresAt > System.currentTimeMillis()) {
            list.add(sc.copy(userAgent = userAgent))
        }
    }

    fun asCookieManager(): CookieManager = object : CookieManager() {
        private var accept = true
        override fun setAcceptCookie(accept: Boolean) {
            this.accept = accept
        }
        override fun acceptCookie(): Boolean = accept
        override fun setCookie(url: String, value: String?) {
            if (!accept || value == null) return
            setCookieString(url, value)
        }
        override fun getCookie(url: String): String? = getCookieString(url)
        override fun removeAllCookies(callback: ValueCallback<Boolean>?) {
            clear()
            callback?.onReceiveValue(true)
        }
        override fun flush() = persist()
    }
}
