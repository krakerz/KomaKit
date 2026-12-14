package rie_zel.komakit.tracker.core.mal

import kotlinx.serialization.json.Json
import okhttp3.Interceptor
import okhttp3.Response
import rie_zel.komakit.tracker.core.parseAs
import java.io.IOException

class MalInterceptor(
    private val tokenStore: MalTokenStore,
    private val clientIdProvider: () -> String,
    private val json: Json,
) : Interceptor {

    private var oauth: MALOAuth? = tokenStore.loadOAuth()
    private val tokenExpired get() = tokenStore.isAuthExpired()

    override fun intercept(chain: Interceptor.Chain): Response {
        if (tokenExpired) {
            throw MALTokenExpired()
        }
        val originalRequest = chain.request()

        if (oauth?.isExpired() == true) {
            refreshToken(chain)
        }

        if (oauth == null) {
            throw IOException("MAL: User is not authenticated")
        }

        val authRequest = originalRequest.newBuilder()
            .addHeader("Authorization", "Bearer ${oauth!!.accessToken}")
            .build()

        return chain.proceed(authRequest)
    }

    fun setAuth(oauth: MALOAuth?) {
        this.oauth = oauth
        tokenStore.saveOAuth(oauth)
    }

    private fun refreshToken(chain: Interceptor.Chain): MALOAuth = synchronized(this) {
        if (tokenExpired) throw MALTokenExpired()
        oauth?.takeUnless { it.isExpired() }?.let { return@synchronized it }

        val response = try {
            chain.proceed(MalApi.refreshTokenRequest(clientIdProvider(), oauth!!))
        } catch (_: Throwable) {
            throw MALTokenRefreshFailed()
        }

        if (response.code == 401) {
            tokenStore.setAuthExpired()
            throw MALTokenExpired()
        }

        return runCatching {
            if (response.isSuccessful) {
                with(json) { response.parseAs<MALOAuth>() }
            } else {
                response.close()
                null
            }
        }
            .getOrNull()
            ?.also {
                this.oauth = it
                tokenStore.saveOAuth(it)
            }
            ?: throw MALTokenRefreshFailed()
    }
}

class MALTitleNotApproved : IOException("MAL: This title can't be added because it is waiting for approval.")
class MALTokenRefreshFailed : IOException("MAL: Failed to refresh account token")
class MALTokenExpired : IOException("MAL: Login has expired")
