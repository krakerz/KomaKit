package eu.kanade.tachiyomi.network.interceptor

import okhttp3.Interceptor
import okhttp3.Response
import rie_zel.komakit.desktop.network.CloudflareChallengeInterceptor
import rie_zel.komakit.desktop.network.CloudflareChallengeSolver
import rie_zel.komakit.desktop.network.SharedCookieStore

class CloudflareInterceptor(
    cookieStore: SharedCookieStore,
    userAgentProvider: () -> String,
    solver: CloudflareChallengeSolver,
) : Interceptor {
    private val delegate = CloudflareChallengeInterceptor(cookieStore, userAgentProvider, solver)
    override fun intercept(chain: Interceptor.Chain): Response = delegate.intercept(chain)
}
