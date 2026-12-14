package eu.kanade.tachiyomi.data.track.anilist

import eu.kanade.tachiyomi.BuildConfig
import okhttp3.Interceptor
import okhttp3.Response
import rie_zel.komakit.tracker.core.anilist.ALOAuth
import rie_zel.komakit.tracker.core.anilist.AlInterceptor
import rie_zel.komakit.tracker.core.anilist.AlTokenStore

class AnilistInterceptor(val anilist: Anilist, token: String?) : Interceptor {

    internal val delegate = AlInterceptor(
        tokenStore = object : AlTokenStore {
            override fun getToken(): String? = token ?: anilist.getPassword().ifEmpty { null }
            override fun loadOAuth(): ALOAuth? = anilist.loadOAuth()
            override fun saveOAuth(oauth: ALOAuth?) = anilist.saveOAuth(oauth)
            override fun onTokenExpired() = anilist.logout()
        },
        userAgent = "KomaKit v${BuildConfig.VERSION_NAME} (${BuildConfig.APPLICATION_ID})",
    )

    override fun intercept(chain: Interceptor.Chain): Response = delegate.intercept(chain)

    fun setAuth(oauth: ALOAuth?) {
        delegate.setAuth(oauth)
    }
}
