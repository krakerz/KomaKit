package eu.kanade.tachiyomi.data.track.anilist

import android.net.Uri
import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.database.models.Track
import eu.kanade.tachiyomi.data.track.TrackerManager
import eu.kanade.tachiyomi.data.track.anilist.dto.ALOAuth
import eu.kanade.tachiyomi.data.track.model.TrackMangaMetadata
import eu.kanade.tachiyomi.data.track.model.TrackSearch
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import rie_zel.komakit.tracker.core.anilist.AlApi
import rie_zel.komakit.tracker.core.model.CoreTrack
import rie_zel.komakit.tracker.core.model.CoreTrackMangaMetadata
import rie_zel.komakit.tracker.core.model.CoreTrackSearch
import uy.kohesive.injekt.injectLazy
import tachiyomi.domain.track.model.Track as DomainTrack

class AnilistApi(val client: OkHttpClient, interceptor: AnilistInterceptor) {

    private val json: Json by injectLazy()

    private val coreApi = AlApi(
        client = client,
        json = json,
        interceptor = interceptor.delegate,
    )

    suspend fun addLibManga(track: Track): Track {
        val updated = coreApi.addLibManga(track.toCoreTrack())
        track.library_id = updated.libraryId
        return track
    }

    suspend fun updateLibManga(track: Track): Track {
        coreApi.updateLibManga(track.toCoreTrack())
        return track
    }

    suspend fun deleteLibManga(track: DomainTrack) {
        coreApi.deleteLibManga(track.libraryId)
    }

    suspend fun search(search: String): List<TrackSearch> =
        coreApi.search(search).map { it.toTrackSearch() }

    suspend fun findLibManga(track: Track, userid: Int): Track? =
        coreApi.findLibManga(track.remote_id, userid)?.toDbTrack()

    suspend fun getLibManga(track: Track, userId: Int): Track =
        coreApi.getLibManga(track.remote_id, userId).toDbTrack()

    fun createOAuth(token: String): ALOAuth = coreApi.createOAuth(token)

    suspend fun getCurrentUser(): Pair<Int, String> = coreApi.getCurrentUser()

    suspend fun getMangaMetadata(track: DomainTrack): TrackMangaMetadata =
        coreApi.getMangaMetadata(track.remoteId).toTrackMangaMetadata()

    suspend fun searchById(id: String): TrackSearch =
        coreApi.searchById(id).toTrackSearch()

    private fun CoreTrackSearch.toTrackSearch(): TrackSearch = TrackSearch.create(TrackerManager.ANILIST).apply {
        remote_id = remoteId
        title = this@toTrackSearch.title
        total_chapters = totalChapters
        cover_url = coverUrl
        summary = this@toTrackSearch.summary
        score = this@toTrackSearch.score
        tracking_url = trackingUrl
        publishing_status = publishingStatus
        publishing_type = publishingType
        start_date = startDate
        authors = this@toTrackSearch.authors
        artists = this@toTrackSearch.artists
    }

    private fun CoreTrack.toDbTrack(): Track = Track.create(TrackerManager.ANILIST).apply {
        remote_id = remoteId
        title = this@toDbTrack.title
        status = this@toDbTrack.status
        score = this@toDbTrack.score
        started_reading_date = startedReadingDate
        finished_reading_date = finishedReadingDate
        last_chapter_read = lastChapterRead
        library_id = libraryId
        total_chapters = totalChapters
        private = privateTrack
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

    companion object {
        @Volatile
        var customClientId: String = ""

        private fun clientId(): String = customClientId.ifBlank { BuildConfig.ANILIST_CLIENT_ID }

        fun hasClientId(): Boolean = clientId().isNotBlank()

        fun mangaUrl(mediaId: Long): String = AlApi.mangaUrl(mediaId)

        fun authUrl(): Uri = AlApi.authUrl(clientId())
    }
}
