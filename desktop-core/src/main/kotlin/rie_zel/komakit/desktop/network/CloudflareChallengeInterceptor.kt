package rie_zel.komakit.desktop.network

import okhttp3.HttpUrl
import okhttp3.Interceptor
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap

class CloudflareException(message: String, cause: Throwable? = null) : IOException(message, cause)

fun interface CloudflareChallengeSolver {
    /**
     * Opens a browser challenge for [url] with [userAgent], stores clearance cookies in [cookieStore],
     * and returns true if clearance was obtained. Throws [CloudflareException] on cancel/timeout.
     */
    fun solve(url: HttpUrl, userAgent: String, cookieStore: SharedCookieStore): Boolean
}

/**
 * Detects Cloudflare challenges (403/503 with cf-mitigated header or JS challenge markers),
 * coalesces parallel requests per host into a single challenge call, and retries once.
 */
class CloudflareChallengeInterceptor(
    private val cookieStore: SharedCookieStore,
    private val userAgentProvider: () -> String,
    private val solver: CloudflareChallengeSolver,
) : Interceptor {

    private val inFlight = ConcurrentHashMap<String, CompletableFuture<Boolean>>()

    override fun intercept(chain: Interceptor.Chain): Response {
        val originalRequest = chain.request()
        val response = chain.proceed(originalRequest)
        if (!isCloudflareChallenge(response)) {
            return response
        }

        response.close()
        val host = originalRequest.url.host.lowercase()
        val solved = solveOncePerHost(host, originalRequest.url)
        if (!solved) {
            throw CloudflareException("Cloudflare challenge not solved for $host")
        }

        val retryRequest = originalRequest.newBuilder().build()
        return chain.proceed(retryRequest)
    }

    private fun solveOncePerHost(host: String, url: HttpUrl): Boolean {
        val existing = inFlight[host]
        if (existing != null) {
            return existing.join()
        }

        val created = CompletableFuture<Boolean>()
        val raceWinner = inFlight.putIfAbsent(host, created)
        if (raceWinner != null) {
            return raceWinner.join()
        }

        return try {
            val result = solver.solve(url, userAgentProvider(), cookieStore)
            created.complete(result)
            result
        } catch (t: Throwable) {
            created.completeExceptionally(t)
            throw if (t is CloudflareException) t else CloudflareException("Challenge failed for $host: ${t.message}", t)
        } finally {
            inFlight.remove(host, created)
        }
    }

    companion object {
        fun isCloudflareChallenge(response: Response): Boolean {
            if (response.code != 403 && response.code != 503) return false
            val server = response.header("server").orEmpty()
            if (response.header("cf-mitigated")?.equals("challenge", ignoreCase = true) == true) return true
            if (server.contains("cloudflare", ignoreCase = true)) {
                val snippet = runCatching { response.peekBody(4096).string() }.getOrNull().orEmpty()
                return snippet.contains("cf-browser-verification") ||
                    snippet.contains("Just a moment...") ||
                    snippet.contains("__cf_chl_")
            }
            return false
        }
    }
}
