package eu.kanade.tachiyomi.ui.webview

import eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor
import eu.kanade.tachiyomi.source.online.HttpSource
import okhttp3.Connection
import okhttp3.Headers
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.ByteString.Companion.decodeBase64
import java.util.Locale
import java.util.concurrent.TimeUnit

data class HttpBasicCredentials(
    val username: String,
    val password: String,
)

object HttpSourceBasicAuth {

    private const val BASIC_PREFIX = "Basic "
    private const val HEADER_AUTHORIZATION = "Authorization"
    private const val HEADER_WWW_AUTHENTICATE = "WWW-Authenticate"
    private const val CLOUDFLARE_INTERCEPTOR_CLASS = "eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor"
    private const val RATE_LIMIT_INTERCEPTOR_CLASS = "eu.kanade.tachiyomi.network.interceptor.RateLimitInterceptor"
    private const val LOGGING_INTERCEPTOR_CLASS = "okhttp3.logging.HttpLoggingInterceptor"
    private const val SYNTHETIC_TIMEOUT_MS = 10_000
    private const val MAX_TERMINAL_CALLS = 4

    fun parseBasicAuthHeader(headerValue: String?): HttpBasicCredentials? {
        if (headerValue.isNullOrBlank()) return null
        val trimmed = headerValue.trim()
        if (!trimmed.startsWith(BASIC_PREFIX, ignoreCase = true)) return null
        val encoded = trimmed.substring(BASIC_PREFIX.length).trim()
        if (encoded.isEmpty()) return null
        val decoded = encoded.decodeBase64()?.utf8() ?: return null
        val separatorIndex = decoded.indexOf(':')
        if (separatorIndex < 0) return null
        val username = decoded.substring(0, separatorIndex)
        val password = decoded.substring(separatorIndex + 1)
        if (username.isEmpty() && password.isEmpty()) return null
        return HttpBasicCredentials(username = username, password = password)
    }

    fun normalizeHost(hostOrAuthority: String?): String? {
        val trimmed = hostOrAuthority?.trim()
        if (trimmed.isNullOrEmpty()) return null
        val candidate = if ("://" in trimmed) trimmed else "http://$trimmed"
        return candidate.toHttpUrlOrNull()?.host?.lowercase(Locale.ROOT)
    }

    fun isHostAllowed(challengeHost: String?, allowedHosts: Set<String>): Boolean {
        val normalized = normalizeHost(challengeHost) ?: return false
        return allowedHosts.any { it.equals(normalized, ignoreCase = true) }
    }

    fun allowedHostsFor(initialUrl: String, source: HttpSource?): Set<String> {
        return buildSet {
            normalizeHost(initialUrl.toHttpUrlOrNull()?.host)?.let(this::add)
            val sourceHost = try {
                source?.baseUrl?.toHttpUrlOrNull()?.host
            } catch (_: Throwable) {
                null
            }
            normalizeHost(sourceHost)?.let(this::add)
        }
    }

    fun resolveFromSource(
        source: HttpSource,
        requestUrl: String,
        challengeHost: String?,
        realm: String?,
    ): HttpBasicCredentials? {
        val allowedHosts = allowedHostsFor(requestUrl, source)
        if (!isHostAllowed(challengeHost, allowedHosts)) return null

        val requestHttpUrl = try {
            requestUrl.toHttpUrlOrNull()
        } catch (_: Throwable) {
            null
        }
        val baseHttpUrl = try {
            source.baseUrl.toHttpUrlOrNull()
        } catch (_: Throwable) {
            null
        }

        // 1. URL-embedded credentials
        extractFromUrl(requestHttpUrl)?.let { return it }
        extractFromUrl(baseHttpUrl)?.let { return it }

        // 2. source.headers Authorization header
        val sourceHeaders = try {
            source.headers
        } catch (_: Throwable) {
            null
        }
        if (sourceHeaders != null) {
            try {
                sourceHeaders
                    .firstOrNull { (name, _) -> name.equals(HEADER_AUTHORIZATION, ignoreCase = true) }
                    ?.let { (_, value) -> parseBasicAuthHeader(value) }
                    ?.let { return it }
            } catch (_: Throwable) {
                // Ignore header inspection failures
            }
        }

        val targetUrl = requestHttpUrl ?: baseHttpUrl ?: return null
        val client = try {
            source.client
        } catch (_: Throwable) {
            return null
        }

        val syntheticRequest = buildSyntheticRequest(targetUrl, sourceHeaders)

        // 3. source.client.authenticator
        try {
            val unauthorizedResponse = buildSyntheticResponse(
                request = syntheticRequest,
                code = 401,
                message = "Unauthorized",
                wwwAuthenticate = buildWwwAuthenticateValue(realm),
            )
            val authenticatedRequest = client.authenticator.authenticate(null, unauthorizedResponse)
            parseBasicAuthHeader(authenticatedRequest?.header(HEADER_AUTHORIZATION))?.let { return it }
        } catch (_: Throwable) {
            // Ignore authenticator failures
        }

        // 4. Local dry-run across application and network interceptors
        val wwwAuthenticate = buildWwwAuthenticateValue(realm)
        try {
            dryRunInterceptors(
                client = client,
                interceptors = client.interceptors,
                initialRequest = syntheticRequest,
                wwwAuthenticate = wwwAuthenticate,
            )?.let { return it }
        } catch (_: Throwable) {
            // Ignore application interceptor failures
        }

        try {
            dryRunInterceptors(
                client = client,
                interceptors = client.networkInterceptors,
                initialRequest = syntheticRequest,
                wwwAuthenticate = wwwAuthenticate,
            )?.let { return it }
        } catch (_: Throwable) {
            // Ignore network interceptor failures
        }

        return null
    }

    private fun extractFromUrl(url: HttpUrl?): HttpBasicCredentials? {
        if (url == null) return null
        return try {
            if (url.username.isNotEmpty() || url.password.isNotEmpty()) {
                HttpBasicCredentials(username = url.username, password = url.password)
            } else {
                null
            }
        } catch (_: Throwable) {
            null
        }
    }

    private fun buildSyntheticRequest(url: HttpUrl, headers: Headers?): Request {
        return Request.Builder()
            .url(url)
            .apply {
                if (headers != null) {
                    headers(headers)
                }
            }
            .get()
            .build()
    }

    private fun buildWwwAuthenticateValue(realm: String?): String {
        return if (realm.isNullOrBlank()) {
            "Basic"
        } else {
            "Basic realm=\"$realm\""
        }
    }

    private fun buildSyntheticResponse(
        request: Request,
        code: Int,
        message: String,
        wwwAuthenticate: String? = null,
    ): Response {
        return Response.Builder()
            .request(request)
            .protocol(Protocol.HTTP_1_1)
            .code(code)
            .message(message)
            .apply {
                if (wwwAuthenticate != null) {
                    header(HEADER_WWW_AUTHENTICATE, wwwAuthenticate)
                }
            }
            .body("".toResponseBody(null))
            .build()
    }

    private fun isExcludedInterceptor(interceptor: Interceptor): Boolean {
        if (interceptor is CloudflareInterceptor) return true
        val className = interceptor.javaClass.name
        return className == CLOUDFLARE_INTERCEPTOR_CLASS ||
            className == RATE_LIMIT_INTERCEPTOR_CLASS ||
            className == LOGGING_INTERCEPTOR_CLASS
    }

    private fun dryRunInterceptors(
        client: OkHttpClient,
        interceptors: List<Interceptor>,
        initialRequest: Request,
        wwwAuthenticate: String,
    ): HttpBasicCredentials? {
        val filtered = interceptors.filterNot(::isExcludedInterceptor)
        if (filtered.isEmpty()) return null

        var capturedCredentials: HttpBasicCredentials? = null
        var sentUnauthorized = false
        var terminalCalls = 0

        fun proceedFrom(index: Int, request: Request): Response {
            if (index >= filtered.size) {
                terminalCalls++
                if (terminalCalls > MAX_TERMINAL_CALLS) {
                    return buildSyntheticResponse(request, code = 200, message = "OK")
                }

                val creds = parseBasicAuthHeader(request.header(HEADER_AUTHORIZATION))
                if (creds != null) {
                    capturedCredentials = creds
                    return buildSyntheticResponse(request, code = 200, message = "OK")
                }

                if (!sentUnauthorized) {
                    sentUnauthorized = true
                    return buildSyntheticResponse(
                        request = request,
                        code = 401,
                        message = "Unauthorized",
                        wwwAuthenticate = wwwAuthenticate,
                    )
                }

                return buildSyntheticResponse(request, code = 200, message = "OK")
            }

            val chain = LocalChain(
                client = client,
                request = request,
                index = index,
                proceedFrom = ::proceedFrom,
            )
            return filtered[index].intercept(chain)
        }

        proceedFrom(0, initialRequest)
        return capturedCredentials
    }

    private class LocalChain(
        private val client: OkHttpClient,
        private val request: Request,
        private val index: Int,
        private val proceedFrom: (Int, Request) -> Response,
    ) : Interceptor.Chain {
        override fun request(): Request = request

        override fun proceed(request: Request): Response = proceedFrom(index + 1, request)

        override fun connection(): Connection? = null

        override fun call() = client.newCall(request)

        override fun connectTimeoutMillis(): Int = SYNTHETIC_TIMEOUT_MS

        override fun withConnectTimeout(timeout: Int, unit: TimeUnit): Interceptor.Chain = this

        override fun readTimeoutMillis(): Int = SYNTHETIC_TIMEOUT_MS

        override fun withReadTimeout(timeout: Int, unit: TimeUnit): Interceptor.Chain = this

        override fun writeTimeoutMillis(): Int = SYNTHETIC_TIMEOUT_MS

        override fun withWriteTimeout(timeout: Int, unit: TimeUnit): Interceptor.Chain = this
    }
}
