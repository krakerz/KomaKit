package eu.kanade.tachiyomi.data.track

import eu.kanade.tachiyomi.data.database.models.Track
import eu.kanade.tachiyomi.data.track.model.TrackSearch
import rie_zel.komakit.plugin.api.model.TrackSearchResult
import rie_zel.komakit.plugin.api.model.TrackStatus

internal fun TrackSearchResult.toTrackSearch(trackerId: Long): TrackSearch = TrackSearch.create(trackerId).apply {
    remote_id = remoteId.toLongOrNull() ?: 0L
    title = this@toTrackSearch.title
    cover_url = coverUrl.orEmpty()
    summary = this@toTrackSearch.summary.orEmpty()
    total_chapters = totalUnits.toLong()
}

internal fun TrackStatus.applyTo(track: Track): Track = track.apply {
    remoteId.toLongOrNull()?.let { remote_id = it }
    this@applyTo.status.toLongOrNull()?.let { this.status = it }
    last_chapter_read = progress
    this@applyTo.score?.let { this.score = it }
}
