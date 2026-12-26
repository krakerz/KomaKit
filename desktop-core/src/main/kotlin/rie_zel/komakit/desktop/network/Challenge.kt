package rie_zel.komakit.desktop.network

import okhttp3.HttpUrl
import java.io.IOException

enum class ChallengeKind { CLOUDFLARE, AWS_WAF, AWS_WAF_CAPTCHA }

/** A browser check a site asked for. [url] is the page to open for it. */
data class Challenge(val url: HttpUrl, val kind: ChallengeKind)

open class CloudflareException(message: String, cause: Throwable? = null) : IOException(message, cause)

class ChallengeRequiredException(val challenge: Challenge) :
    CloudflareException("${challenge.url.host} needs a check in the browser. Open the source in Browse to solve it.")
