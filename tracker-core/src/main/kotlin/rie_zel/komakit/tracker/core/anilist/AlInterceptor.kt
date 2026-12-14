package rie_zel.komakit.tracker.core.anilist

import okhttp3.Interceptor
import okhttp3.Response
import java.io.IOException

class AlInterceptor(
    private val tokenStore: AlTokenStore,
    private val userAgent: String,
) : Interceptor {

    private var token: String? = tokenStore.getToken()

    /**
     * Anilist returns the date without milliseconds. We fix that and make the token expire 1 minute
     * before its original expiration date.
     */
    private var oauth: ALOAuth? = null
        set(value) {
            field = value?.copy(expires = value.expires * 1000 - 60 * 1000)
        }

    override fun intercept(chain: Interceptor.Chain): Response {
        val originalRequest = chain.request()

        if (token.isNullOrEmpty()) {
            token = tokenStore.getToken()
        }
        if (token.isNullOrEmpty()) {
            throw Exception("Not authenticated with Anilist")
        }
        if (oauth == null) {
            oauth = tokenStore.loadOAuth()
        }
        if (oauth!!.isExpired()) {
            tokenStore.onTokenExpired()
            throw IOException("Token expired")
        }
        if (oauth == null) {
            throw IOException("No authentication token")
        }

        val authRequest = originalRequest.newBuilder()
            .addHeader("Authorization", "Bearer ${oauth!!.accessToken}")
            .header("User-Agent", userAgent)
            .build()

        return chain.proceed(authRequest)
    }

    fun setAuth(oauth: ALOAuth?) {
        token = oauth?.accessToken
        this.oauth = oauth
        tokenStore.saveOAuth(oauth)
    }
}
