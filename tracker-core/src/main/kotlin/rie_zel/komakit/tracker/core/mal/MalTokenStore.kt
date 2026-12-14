package rie_zel.komakit.tracker.core.mal

interface MalTokenStore {
    fun loadOAuth(): MALOAuth?
    fun saveOAuth(oauth: MALOAuth?)
    fun isAuthExpired(): Boolean
    fun setAuthExpired()
}
