package rie_zel.komakit.desktop.network

import okhttp3.Interceptor
import okhttp3.Response

/**
 * Sends a clearance cookie with the User-Agent it was issued to, the only one it is valid with.
 * A network interceptor: it needs the final Cookie header, and has to win over an extension's own User-Agent.
 */
class ClearanceUserAgentInterceptor(private val cookieStore: SharedCookieStore) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val userAgent = request.header("Cookie")?.let { cookieStore.clearanceUserAgent(request.url, it) }
            ?: return chain.proceed(request)
        val builder = request.newBuilder().header("User-Agent", userAgent)
        // Client hints that describe another browser would contradict it.
        request.headers.names()
            .filter { it.startsWith("sec-ch-ua", ignoreCase = true) }
            .forEach { builder.removeHeader(it) }
        return chain.proceed(builder.build())
    }
}
