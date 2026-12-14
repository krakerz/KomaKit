package rie_zel.komakit.bundled.myanimelist

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.api.model.AuthKind
import rie_zel.komakit.plugin.api.model.AuthSpec
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import rie_zel.komakit.plugin.api.model.TrackEntryRef
import rie_zel.komakit.plugin.api.model.TrackProgress
import rie_zel.komakit.plugin.api.model.TrackSearchResult
import rie_zel.komakit.plugin.api.model.TrackStatus
import rie_zel.komakit.tracker.core.PkceUtil
import rie_zel.komakit.tracker.core.mal.MALOAuth
import rie_zel.komakit.tracker.core.mal.MalApi
import rie_zel.komakit.tracker.core.mal.MalConstants
import rie_zel.komakit.tracker.core.mal.MalInterceptor
import rie_zel.komakit.tracker.core.mal.MalTokenStore
import rie_zel.komakit.tracker.core.model.CoreTrack

@OptIn(ProvisionalPluginApi::class)
class MalPlugin(context: Context) : KomaKitPlugin, TrackerPlugin, PluginSettingsProvider {

    override val descriptor: PluginDescriptor = PluginDescriptor(
        id = PLUGIN_ID,
        name = "MyAnimeList",
        version = BuildConfig.VERSION_NAME,
        description = "Track manga progress with MyAnimeList.",
        capabilities = setOf(Capability.TRACKER, Capability.SETTINGS),
        enabledByDefault = true,
    )

    override val capabilities: PluginCapabilities = PluginCapabilities(
        tracker = this,
        settings = this,
    )

    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
    }

    @Volatile
    private var customClientId: String = prefs.getString(KEY_CUSTOM_CLIENT_ID, "").orEmpty()

    private fun clientId(): String = customClientId.ifBlank { BuildConfig.MAL_CLIENT_ID }

    private val tokenStore = object : MalTokenStore {
        override fun loadOAuth(): MALOAuth? {
            val raw = prefs.getString(KEY_OAUTH, null) ?: return null
            return runCatching { json.decodeFromString<MALOAuth>(raw) }.getOrNull()
        }

        override fun saveOAuth(oauth: MALOAuth?) {
            prefs.edit {
                if (oauth == null) {
                    remove(KEY_OAUTH)
                } else {
                    putString(KEY_OAUTH, json.encodeToString(oauth))
                }
            }
        }

        override fun isAuthExpired(): Boolean = prefs.getBoolean(KEY_AUTH_EXPIRED, false)

        override fun setAuthExpired() {
            prefs.edit { putBoolean(KEY_AUTH_EXPIRED, true) }
        }
    }

    private val interceptor = MalInterceptor(
        tokenStore = tokenStore,
        clientIdProvider = ::clientId,
        json = json,
    )

    private val api = MalApi(
        client = OkHttpClient(),
        json = json,
        clientIdProvider = ::clientId,
        interceptor = interceptor,
    )

    override suspend fun settingsSchema(): SettingsSchema = SettingsSchema(
        items = listOf(
            SettingItem.Header(title = "OAuth"),
            SettingItem.Text(
                key = CLIENT_ID_KEY,
                title = "Client ID",
                summary = "Optional custom OAuth Client ID (redirect URI: $REDIRECT_URI). " +
                    "Leave blank to use the built-in key.",
                default = "",
                secret = false,
            ),
        ),
    )

    override suspend fun onSettingsChanged(values: Map<String, SettingValue>) {
        val newId = (values[CLIENT_ID_KEY] as? SettingValue.Str)?.value?.trim().orEmpty()
        customClientId = newId
        prefs.edit { putString(KEY_CUSTOM_CLIENT_ID, newId) }
    }

    override suspend fun trackerName(): String = "MyAnimeList"

    override suspend fun authSpec(): AuthSpec {
        val verifier = PkceUtil.generateCodeVerifier()
        prefs.edit { putString(KEY_PKCE_VERIFIER, verifier) }
        return AuthSpec(
            kind = AuthKind.OAUTH,
            url = MalApi.authUrl(clientId(), verifier).toString(),
        )
    }

    override suspend fun completeAuth(params: Map<String, String>): Boolean {
        val code = params["code"]?.trim().orEmpty()
        if (code.isBlank()) return false
        val verifier = prefs.getString(KEY_PKCE_VERIFIER, "").orEmpty()
        if (verifier.isBlank()) return false
        prefs.edit { remove(KEY_PKCE_VERIFIER) }

        return try {
            val oauth = api.getAccessToken(code, verifier)
            prefs.edit { putBoolean(KEY_AUTH_EXPIRED, false) }
            interceptor.setAuth(oauth)
            val username = api.getCurrentUser()
            prefs.edit { putString(KEY_USERNAME, username) }
            true
        } catch (_: Throwable) {
            logout()
            false
        }
    }

    override suspend fun logout() {
        prefs.edit {
            remove(KEY_OAUTH)
            remove(KEY_USERNAME)
            putBoolean(KEY_AUTH_EXPIRED, false)
        }
        interceptor.setAuth(null)
    }

    override suspend fun search(query: String, contentType: ContentType): List<TrackSearchResult> {
        val results = when {
            query.startsWith(SEARCH_ID_PREFIX) -> {
                val id = query.substringAfter(SEARCH_ID_PREFIX).toIntOrNull()
                if (id != null) listOf(api.getMangaDetails(id)) else api.search(query)
            }
            query.startsWith(SEARCH_LIST_PREFIX) -> {
                api.findListItems(query.substringAfter(SEARCH_LIST_PREFIX))
            }
            else -> api.search(query)
        }
        return results.map { item ->
            TrackSearchResult(
                remoteId = item.remoteId.toString(),
                title = item.title,
                coverUrl = item.coverUrl.ifBlank { null },
                summary = item.summary.ifBlank { null },
                totalUnits = item.totalChapters.toInt(),
            )
        }
    }

    override suspend fun bind(entry: TrackEntryRef, remoteId: String): TrackStatus {
        val parsedId = remoteId.toLongOrNull()
            ?: throw IllegalArgumentException("Invalid remoteId: $remoteId")
        val existing = api.findListItem(CoreTrack(remoteId = parsedId, title = entry.title))
        val target = if (existing != null) {
            api.updateItem(existing)
        } else {
            api.updateItem(
                CoreTrack(
                    remoteId = parsedId,
                    title = entry.title,
                    status = MalConstants.PLAN_TO_READ,
                    score = 0.0,
                ),
            )
        }
        return target.toTrackStatus()
    }

    override suspend fun updateProgress(remoteId: String, progress: TrackProgress): TrackStatus {
        val parsedId = remoteId.toLongOrNull()
            ?: throw IllegalArgumentException("Invalid remoteId: $remoteId")
        val current = api.findListItem(CoreTrack(remoteId = parsedId))
            ?: CoreTrack(remoteId = parsedId, status = MalConstants.READING)
        current.lastChapterRead = progress.progress
        progress.status?.toLongOrNull()?.let { current.status = it }
        progress.score?.let { current.score = it }
        return api.updateItem(current).toTrackStatus()
    }

    override suspend fun getStatus(remoteId: String): TrackStatus? {
        val parsedId = remoteId.toLongOrNull() ?: return null
        return api.findListItem(CoreTrack(remoteId = parsedId))?.toTrackStatus()
    }

    private fun CoreTrack.toTrackStatus(): TrackStatus = TrackStatus(
        remoteId = remoteId.toString(),
        status = status.toString(),
        progress = lastChapterRead,
        score = score,
    )

    companion object {
        const val PLUGIN_ID = "rie_zel.komakit.bundled.myanimelist"
        const val CLIENT_ID_KEY = "client_id"
        private const val REDIRECT_URI = "komakit://myanimelist-auth"
        private const val PREFS_NAME = "mal_plugin_prefs"
        private const val KEY_OAUTH = "oauth"
        private const val KEY_USERNAME = "username"
        private const val KEY_AUTH_EXPIRED = "auth_expired"
        private const val KEY_PKCE_VERIFIER = "pkce_verifier"
        private const val KEY_CUSTOM_CLIENT_ID = "custom_client_id"
        private const val SEARCH_ID_PREFIX = "id:"
        private const val SEARCH_LIST_PREFIX = "my:"
    }
}
