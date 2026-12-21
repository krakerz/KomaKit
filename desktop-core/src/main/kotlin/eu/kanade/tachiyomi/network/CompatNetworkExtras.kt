@file:Suppress("unused")

package eu.kanade.tachiyomi.network

import android.webkit.CookieManager
import okhttp3.CacheControl
import okhttp3.Call
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request

interface ProgressListener {
    fun update(bytesRead: Long, contentLength: Long, done: Boolean)
}

fun OkHttpClient.newCachelessCallWithProgress(request: Request, listener: ProgressListener): Call =
    newCall(request.newBuilder().cacheControl(CacheControl.FORCE_NETWORK).build())

open class AndroidCookieJar : CookieJar {
    private val manager: CookieManager get() = CookieManager.getInstance()

    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        val urlStr = url.toString()
        for (c in cookies) {
            manager.setCookie(urlStr, c.toString())
        }
    }

    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        val raw = manager.getCookie(url.toString()) ?: return emptyList()
        return raw.split(";").mapNotNull { part ->
            Cookie.parse(url, part.trim())
        }
    }
}
