package eu.kanade.tachiyomi.plugin.bundled

import android.net.Uri
import eu.kanade.domain.track.service.TrackPreferences
import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.database.models.Track
import eu.kanade.tachiyomi.data.track.Tracker
import eu.kanade.tachiyomi.data.track.TrackerManager
import eu.kanade.tachiyomi.data.track.anilist.AnilistApi
import eu.kanade.tachiyomi.data.track.myanimelist.MyAnimeListApi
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
import rie_zel.komakit.plugin.host.BundledPlugin

@OptIn(ProvisionalPluginApi::class)
class BundledTrackerPlugin(
    id: String,
    name: String,
    description: String,
    private val redirectUri: String,
    private val authParamKey: String,
    private val trackerProvider: () -> Tracker,
    private val authUrlProvider: () -> Uri,
    private val onClientIdChanged: (String) -> Unit,
    version: String = BuildConfig.VERSION_NAME,
) : KomaKitPlugin, TrackerPlugin, PluginSettingsProvider {

    override val descriptor: PluginDescriptor = PluginDescriptor(
        id = id,
        name = name,
        version = version,
        description = description,
        capabilities = setOf(Capability.TRACKER, Capability.SETTINGS),
        enabledByDefault = true,
    )

    override val capabilities: PluginCapabilities = PluginCapabilities(
        tracker = this,
        settings = this,
    )

    override suspend fun settingsSchema(): SettingsSchema = SettingsSchema(
        items = listOf(
            SettingItem.Header(title = "OAuth"),
            SettingItem.Text(
                key = CLIENT_ID_KEY,
                title = "Client ID",
                summary = "Optional custom OAuth Client ID (redirect URI: $redirectUri). " +
                    "Leave blank to use the built-in key.",
                default = "",
                secret = false,
            ),
        ),
    )

    override suspend fun onSettingsChanged(values: Map<String, SettingValue>) {
        val clientId = (values[CLIENT_ID_KEY] as? SettingValue.Str)?.value?.trim().orEmpty()
        onClientIdChanged(clientId)
    }

    override suspend fun trackerName(): String = trackerProvider().name

    override suspend fun authSpec(): AuthSpec = AuthSpec(
        kind = AuthKind.OAUTH,
        url = authUrlProvider().toString(),
    )

    override suspend fun completeAuth(params: Map<String, String>): Boolean {
        val tracker = trackerProvider()
        val token = params[authParamKey]?.trim().orEmpty()
        if (token.isNotBlank()) {
            tracker.login("", token)
        }
        return tracker.isLoggedIn
    }

    override suspend fun logout() {
        trackerProvider().logout()
    }

    override suspend fun search(query: String, contentType: ContentType): List<TrackSearchResult> {
        return trackerProvider().search(query).map { result ->
            TrackSearchResult(
                remoteId = result.remote_id.toString(),
                title = result.title,
                coverUrl = result.cover_url.ifBlank { null },
                summary = result.summary.ifBlank { null },
                totalUnits = result.total_chapters.toInt(),
            )
        }
    }

    override suspend fun bind(entry: TrackEntryRef, remoteId: String): TrackStatus {
        val tracker = trackerProvider()
        val dbTrack = Track.create(tracker.id).apply {
            manga_id = entry.mangaId
            title = entry.title
            remote_id = remoteId.toLongOrNull()
                ?: throw IllegalArgumentException("Invalid remoteId: $remoteId")
        }
        return tracker.bind(dbTrack).toTrackStatus()
    }

    override suspend fun updateProgress(remoteId: String, progress: TrackProgress): TrackStatus {
        val tracker = trackerProvider()
        val parsedId = remoteId.toLongOrNull()
            ?: throw IllegalArgumentException("Invalid remoteId: $remoteId")
        val dbTrack = Track.create(tracker.id).apply {
            remote_id = parsedId
        }
        val refreshed = tracker.refresh(dbTrack)
        refreshed.last_chapter_read = progress.progress
        progress.status?.toLongOrNull()?.let { refreshed.status = it }
        progress.score?.let { refreshed.score = it }
        return tracker.update(refreshed, didReadChapter = true).toTrackStatus()
    }

    override suspend fun getStatus(remoteId: String): TrackStatus? {
        val tracker = trackerProvider()
        val parsedId = remoteId.toLongOrNull() ?: return null
        val dbTrack = Track.create(tracker.id).apply {
            remote_id = parsedId
        }
        return tracker.refresh(dbTrack).toTrackStatus()
    }

    private fun Track.toTrackStatus(): TrackStatus = TrackStatus(
        remoteId = remote_id.toString(),
        status = status.toString(),
        progress = last_chapter_read,
        score = score,
    )

    companion object {
        const val CLIENT_ID_KEY = "client_id"
    }
}

object BundledTrackerPlugins {
    const val MYANIMELIST_ID = "rie_zel.komakit.bundled.myanimelist"
    const val ANILIST_ID = "rie_zel.komakit.bundled.anilist"

    private const val MAL_REDIRECT_URI = "komakit://myanimelist-auth"
    private const val ANILIST_REDIRECT_URI = "komakit://anilist-auth"

    fun myAnimeList(
        trackerManagerProvider: () -> TrackerManager,
        trackPreferencesProvider: () -> TrackPreferences,
    ): BundledPlugin = BundledPlugin(
        descriptor = PluginDescriptor(
            id = MYANIMELIST_ID,
            name = "MyAnimeList",
            version = BuildConfig.VERSION_NAME,
            description = "Track manga progress with MyAnimeList.",
            capabilities = setOf(Capability.TRACKER, Capability.SETTINGS),
            enabledByDefault = true,
        ),
        factory = {
            BundledTrackerPlugin(
                id = MYANIMELIST_ID,
                name = "MyAnimeList",
                description = "Track manga progress with MyAnimeList.",
                redirectUri = MAL_REDIRECT_URI,
                authParamKey = "code",
                trackerProvider = { trackerManagerProvider().myAnimeList },
                authUrlProvider = {
                    MyAnimeListApi.authUrl(
                        trackPreferencesProvider(),
                        trackerManagerProvider().myAnimeList,
                    )
                },
                onClientIdChanged = { MyAnimeListApi.customClientId = it },
            )
        },
    )

    fun aniList(
        trackerManagerProvider: () -> TrackerManager,
    ): BundledPlugin = BundledPlugin(
        descriptor = PluginDescriptor(
            id = ANILIST_ID,
            name = "AniList",
            version = BuildConfig.VERSION_NAME,
            description = "Track manga progress with AniList.",
            capabilities = setOf(Capability.TRACKER, Capability.SETTINGS),
            enabledByDefault = true,
        ),
        factory = {
            BundledTrackerPlugin(
                id = ANILIST_ID,
                name = "AniList",
                description = "Track manga progress with AniList.",
                redirectUri = ANILIST_REDIRECT_URI,
                authParamKey = "access_token",
                trackerProvider = { trackerManagerProvider().aniList },
                authUrlProvider = { AnilistApi.authUrl() },
                onClientIdChanged = { AnilistApi.customClientId = it },
            )
        },
    )
}
