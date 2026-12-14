package rie_zel.komakit.bundled.anilist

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
import rie_zel.komakit.tracker.core.anilist.ALOAuth
import rie_zel.komakit.tracker.core.anilist.AlApi
import rie_zel.komakit.tracker.core.anilist.AlConstants
import rie_zel.komakit.tracker.core.anilist.AlInterceptor
import rie_zel.komakit.tracker.core.anilist.AlTokenStore
import rie_zel.komakit.tracker.core.model.CoreTrack

@OptIn(ProvisionalPluginApi::class)
class AnilistPlugin(context: Context) : KomaKitPlugin, TrackerPlugin, PluginSettingsProvider {

    override val descriptor: PluginDescriptor = PluginDescriptor(
        id = PLUGIN_ID,
        name = "AniList",
        version = BuildConfig.VERSION_NAME,
        description = "Track manga progress with AniList.",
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

    private fun clientId(): String = customClientId.ifBlank { BuildConfig.ANILIST_CLIENT_ID }

    private val tokenStore = object : AlTokenStore {
        override fun getToken(): String? = prefs.getString(KEY_ACCESS_TOKEN, null)

        override fun loadOAuth(): ALOAuth? {
            val raw = prefs.getString(KEY_OAUTH, null) ?: return null
            return runCatching { json.decodeFromString<ALOAuth>(raw) }.getOrNull()
        }

        override fun saveOAuth(oauth: ALOAuth?) {
            prefs.edit {
                if (oauth == null) {
                    remove(KEY_OAUTH)
                    remove(KEY_ACCESS_TOKEN)
                } else {
                    putString(KEY_OAUTH, json.encodeToString(oauth))
                    putString(KEY_ACCESS_TOKEN, oauth.accessToken)
                }
            }
        }

        override fun onTokenExpired() {
            prefs.edit {
                remove(KEY_OAUTH)
                remove(KEY_ACCESS_TOKEN)
                remove(KEY_USER_ID)
            }
        }
    }

    private val interceptor = AlInterceptor(
        tokenStore = tokenStore,
        userAgent = "KomaKit AniList Plugin v${BuildConfig.VERSION_NAME} (${BuildConfig.APPLICATION_ID})",
    )

    private val api = AlApi(
        client = OkHttpClient(),
        json = json,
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

    override suspend fun trackerName(): String = "AniList"

    override suspend fun authSpec(): AuthSpec = AuthSpec(
        kind = AuthKind.OAUTH,
        url = AlApi.authUrl(clientId()).toString(),
    )

    override suspend fun completeAuth(params: Map<String, String>): Boolean {
        val token = params["access_token"]?.trim().orEmpty()
        if (token.isBlank()) return false

        return try {
            val oauth = api.createOAuth(token)
            interceptor.setAuth(oauth)
            val (userId, scoreType) = api.getCurrentUser()
            prefs.edit {
                putInt(KEY_USER_ID, userId)
                putString(KEY_SCORE_TYPE, scoreType)
            }
            true
        } catch (_: Throwable) {
            logout()
            false
        }
    }

    override suspend fun logout() {
        prefs.edit {
            remove(KEY_OAUTH)
            remove(KEY_ACCESS_TOKEN)
            remove(KEY_USER_ID)
        }
        interceptor.setAuth(null)
    }

    override suspend fun search(query: String, contentType: ContentType): List<TrackSearchResult> {
        return api.search(query).map { item ->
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
        val userId = requireUserId()
        val existing = api.findLibManga(parsedId, userId)
        val target = if (existing != null) {
            api.updateLibManga(existing)
        } else {
            api.addLibManga(
                CoreTrack(
                    remoteId = parsedId,
                    title = entry.title,
                    status = AlConstants.PLAN_TO_READ,
                    score = 0.0,
                ),
            )
        }
        return target.toTrackStatus()
    }

    override suspend fun updateProgress(remoteId: String, progress: TrackProgress): TrackStatus {
        val parsedId = remoteId.toLongOrNull()
            ?: throw IllegalArgumentException("Invalid remoteId: $remoteId")
        val userId = requireUserId()
        val current = api.findLibManga(parsedId, userId)
            ?: throw IllegalStateException("Track $parsedId not found on AniList")
        current.lastChapterRead = progress.progress
        progress.status?.toLongOrNull()?.let { current.status = it }
        progress.score?.let { current.score = it }
        return api.updateLibManga(current).toTrackStatus()
    }

    override suspend fun getStatus(remoteId: String): TrackStatus? {
        val parsedId = remoteId.toLongOrNull() ?: return null
        val userId = prefs.getInt(KEY_USER_ID, -1).takeIf { it > 0 } ?: return null
        return api.findLibManga(parsedId, userId)?.toTrackStatus()
    }

    private suspend fun requireUserId(): Int {
        val cached = prefs.getInt(KEY_USER_ID, -1)
        if (cached > 0) return cached
        val (userId, scoreType) = api.getCurrentUser()
        prefs.edit {
            putInt(KEY_USER_ID, userId)
            putString(KEY_SCORE_TYPE, scoreType)
        }
        return userId
    }

    private fun CoreTrack.toTrackStatus(): TrackStatus = TrackStatus(
        remoteId = remoteId.toString(),
        status = status.toString(),
        progress = lastChapterRead,
        score = score,
    )

    companion object {
        const val PLUGIN_ID = "rie_zel.komakit.bundled.anilist"
        const val CLIENT_ID_KEY = "client_id"
        private const val REDIRECT_URI = "komakit://anilist-auth"
        private const val PREFS_NAME = "anilist_plugin_prefs"
        private const val KEY_OAUTH = "oauth"
        private const val KEY_ACCESS_TOKEN = "access_token"
        private const val KEY_USER_ID = "user_id"
        private const val KEY_SCORE_TYPE = "score_type"
        private const val KEY_CUSTOM_CLIENT_ID = "custom_client_id"
    }
}
