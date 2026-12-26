package eu.kanade.tachiyomi.network.interceptor

import okhttp3.Interceptor
import okhttp3.Response
import rie_zel.komakit.desktop.network.Challenge
import rie_zel.komakit.desktop.network.ChallengeKind
import rie_zel.komakit.desktop.network.ChallengeRequiredException

/**
 * Turns the challenge pages of Cloudflare and AWS WAF into a [ChallengeRequiredException].
 * Solving one takes a person and a browser window, so nothing here waits for it.
 *
 * The name is fixed: the library in every extension refuses a client without an interceptor called like this.
 */
class CloudflareInterceptor(private val onChallenge: (Challenge) -> Unit) : Interceptor {

    override fun intercept(chain: Interceptor.Chain): Response {
        val response = chain.proceed(chain.request())
        val kind = challengeKind(response) ?: return response
        response.close()

        // The request that was answered: a redirect may have led to another host.
        val request = response.request
        val url = if (request.method == "GET") request.url else request.url.resolve("/") ?: request.url
        val challenge = Challenge(url, kind)
        onChallenge(challenge)
        throw ChallengeRequiredException(challenge)
    }

    private fun challengeKind(response: Response): ChallengeKind? {
        if (isCloudflareChallenge(response)) return ChallengeKind.CLOUDFLARE
        return when (response.header("x-amzn-waf-action")?.lowercase()) {
            "challenge" -> ChallengeKind.AWS_WAF.takeIf { response.code == 202 || response.code == 405 }
            "captcha" -> ChallengeKind.AWS_WAF_CAPTCHA
            else -> null
        }
    }

    private fun isCloudflareChallenge(response: Response): Boolean {
        if (response.code != 403 && response.code != 503) return false
        if (response.header("cf-mitigated").equals("challenge", ignoreCase = true)) return true
        if (!response.header("server").orEmpty().contains("cloudflare", ignoreCase = true)) return false
        val snippet = runCatching { response.peekBody(4096).string() }.getOrNull().orEmpty()
        return snippet.contains("cf-browser-verification") ||
            snippet.contains("Just a moment...") ||
            snippet.contains("__cf_chl_")
    }
}
