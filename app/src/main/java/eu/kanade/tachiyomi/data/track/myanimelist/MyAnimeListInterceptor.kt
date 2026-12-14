package eu.kanade.tachiyomi.data.track.myanimelist

import kotlinx.serialization.json.Json
import okhttp3.Interceptor
import okhttp3.Response
import rie_zel.komakit.tracker.core.mal.MALOAuth
import rie_zel.komakit.tracker.core.mal.MalInterceptor
import rie_zel.komakit.tracker.core.mal.MalTokenStore
import uy.kohesive.injekt.injectLazy

class MyAnimeListInterceptor(private val myanimelist: MyAnimeList) : Interceptor {

    private val json: Json by injectLazy()

    internal val delegate = MalInterceptor(
        tokenStore = object : MalTokenStore {
            override fun loadOAuth(): MALOAuth? = myanimelist.loadOAuth()
            override fun saveOAuth(oauth: MALOAuth?) = myanimelist.saveOAuth(oauth)
            override fun isAuthExpired(): Boolean = myanimelist.getIfAuthExpired()
            override fun setAuthExpired() = myanimelist.setAuthExpired()
        },
        clientIdProvider = MyAnimeListApi::clientId,
        json = json,
    )

    override fun intercept(chain: Interceptor.Chain): Response = delegate.intercept(chain)

    fun setAuth(oauth: MALOAuth?) {
        delegate.setAuth(oauth)
    }
}

typealias MALTitleNotApproved = rie_zel.komakit.tracker.core.mal.MALTitleNotApproved
typealias MALTokenRefreshFailed = rie_zel.komakit.tracker.core.mal.MALTokenRefreshFailed
typealias MALTokenExpired = rie_zel.komakit.tracker.core.mal.MALTokenExpired
