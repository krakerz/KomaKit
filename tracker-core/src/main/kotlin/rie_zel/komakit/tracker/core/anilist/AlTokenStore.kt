package rie_zel.komakit.tracker.core.anilist

interface AlTokenStore {
    fun getToken(): String?
    fun loadOAuth(): ALOAuth?
    fun saveOAuth(oauth: ALOAuth?)
    fun onTokenExpired()
}
