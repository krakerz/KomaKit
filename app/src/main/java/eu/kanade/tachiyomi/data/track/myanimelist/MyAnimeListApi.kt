package eu.kanade.tachiyomi.data.track.myanimelist

import android.net.Uri
import eu.kanade.domain.track.service.TrackPreferences
import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.database.models.Track
import eu.kanade.tachiyomi.data.track.model.TrackMangaMetadata
import eu.kanade.tachiyomi.data.track.model.TrackSearch
import eu.kanade.tachiyomi.data.track.myanimelist.dto.MALOAuth
import eu.kanade.tachiyomi.util.PkceUtil
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request
import rie_zel.komakit.tracker.core.mal.MalApi
import rie_zel.komakit.tracker.core.model.CoreTrack
import rie_zel.komakit.tracker.core.model.CoreTrackMangaMetadata
import rie_zel.komakit.tracker.core.model.CoreTrackSearch
import uy.kohesive.injekt.injectLazy
import tachiyomi.domain.track.model.Track as DomainTrack

class MyAnimeListApi(
    private val trackId: Long,
    client: OkHttpClient,
    interceptor: MyAnimeListInterceptor,
) {

    private val json: Json by injectLazy()

    private val coreApi = MalApi(
        client = client,
        json = json,
        clientIdProvider = ::clientId,
        interceptor = interceptor.delegate,
    )

    suspend fun getAccessToken(
        authCode: String,
        codeVerifier: String,
    ): MALOAuth = coreApi.getAccessToken(authCode, codeVerifier)

    suspend fun getCurrentUser(): String = coreApi.getCurrentUser()

    suspend fun search(query: String): List<TrackSearch> =
        coreApi.search(query).map { it.toTrackSearch() }

    suspend fun getMangaDetails(id: Int): TrackSearch =
        coreApi.getMangaDetails(id).toTrackSearch()

    suspend fun updateItem(track: Track): Track =
        coreApi.updateItem(track.toCoreTrack()).applyTo(track)

    suspend fun deleteItem(track: DomainTrack) {
        coreApi.deleteItem(track.remoteId)
    }

    suspend fun findListItem(track: Track): Track? =
        coreApi.findListItem(track.toCoreTrack())?.let { core ->
            track.total_chapters = core.totalChapters
            core.applyTo(track)
        }

    suspend fun findListItems(query: String, offset: Int = 0): List<TrackSearch> =
        coreApi.findListItems(query, offset).map { it.toTrackSearch() }

    suspend fun getMangaMetadata(track: DomainTrack): TrackMangaMetadata =
        coreApi.getMangaMetadata(track.remoteId).toTrackMangaMetadata()

    private fun CoreTrackSearch.toTrackSearch(): TrackSearch = TrackSearch.create(trackId).apply {
        remote_id = remoteId
        title = this@toTrackSearch.title
        summary = this@toTrackSearch.summary
        total_chapters = totalChapters
        score = this@toTrackSearch.score
        cover_url = coverUrl
        tracking_url = trackingUrl
        publishing_status = publishingStatus
        publishing_type = publishingType
        start_date = startDate
        artists = this@toTrackSearch.artists
        authors = this@toTrackSearch.authors
    }

    private fun CoreTrackMangaMetadata.toTrackMangaMetadata(): TrackMangaMetadata = TrackMangaMetadata(
        remoteId = remoteId,
        title = title,
        thumbnailUrl = thumbnailUrl,
        description = description,
        authors = authors,
        artists = artists,
    )

    private fun Track.toCoreTrack(): CoreTrack = CoreTrack(
        remoteId = remote_id,
        title = title,
        status = status,
        score = score,
        lastChapterRead = last_chapter_read,
        totalChapters = total_chapters,
        libraryId = library_id,
        startedReadingDate = started_reading_date,
        finishedReadingDate = finished_reading_date,
        privateTrack = private,
    )

    private fun CoreTrack.applyTo(track: Track): Track = track.apply {
        status = this@applyTo.status
        last_chapter_read = lastChapterRead
        score = this@applyTo.score
        total_chapters = totalChapters
        started_reading_date = startedReadingDate
        finished_reading_date = finishedReadingDate
    }

    companion object {
        @Volatile
        var customClientId: String = ""

        internal fun clientId(): String = customClientId.ifBlank { BuildConfig.MAL_CLIENT_ID }

        fun hasClientId(): Boolean = clientId().isNotBlank()

        fun authUrl(trackPreferences: TrackPreferences, tracker: MyAnimeList): Uri =
            MalApi.authUrl(clientId(), newLoginCodeVerifier(trackPreferences, tracker))

        fun mangaUrl(id: Long): Uri = MalApi.mangaUrl(id)

        fun refreshTokenRequest(oauth: MALOAuth): Request =
            MalApi.refreshTokenRequest(clientId(), oauth)

        private fun newLoginCodeVerifier(trackPreferences: TrackPreferences, tracker: MyAnimeList): String {
            return PkceUtil.generateCodeVerifier()
                .also { trackPreferences.trackPkceCodeVerifier(tracker).set(it) }
        }
    }
}
