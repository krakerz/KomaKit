@file:Suppress("unused")

package eu.kanade.tachiyomi.network

import android.content.Context
import android.webkit.CookieManager
import okhttp3.Cache
import okhttp3.OkHttpClient
import rie_zel.komakit.desktop.network.Challenge
import rie_zel.komakit.desktop.network.ClearanceUserAgentInterceptor
import rie_zel.komakit.desktop.network.SharedCookieStore
import java.io.File
import java.util.concurrent.TimeUnit

class HttpException(val code: Int) : IllegalStateException("HTTP error $code")

open class NetworkHelper(
    context: Context,
    val cookieStore: SharedCookieStore = SharedCookieStore(File(context.getFilesDir(), "cookies.json")),
    private val userAgent: String = DEFAULT_USER_AGENT,
    private val onChallenge: (Challenge) -> Unit = {},
) {
    init {
        CookieManager.install(cookieStore.asCookieManager())
    }

    open val cookieJar: AndroidCookieJar = cookieStore

    open val client: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .cookieJar(cookieStore)
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(120, TimeUnit.SECONDS)
            .cache(Cache(File(context.getCacheDir(), "network_cache"), 10L * 1024 * 1024))
            .addInterceptor(eu.kanade.tachiyomi.network.interceptor.UncaughtExceptionInterceptor())
            .addInterceptor(eu.kanade.tachiyomi.network.interceptor.UserAgentInterceptor(::defaultUserAgentProvider))
            .addInterceptor(eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor(onChallenge))
            .addNetworkInterceptor(ClearanceUserAgentInterceptor(cookieStore))
            .build()
    }

    open val cloudflareClient: OkHttpClient get() = client

    fun defaultUserAgentProvider(): String = userAgent

    companion object {
        /**
         * The Android app's default (`NetworkPreferences`): some sites send a desktop browser another page, and extensions
         * are written for the one a phone gets.
         */
        const val DEFAULT_USER_AGENT =
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/149.0.0.0 Mobile Safari/537.36"
    }
}
