package rie_zel.komakit.tracker.core.model

data class CoreTrack(
    var remoteId: Long = 0L,
    var title: String = "",
    var status: Long = 0L,
    var score: Double = 0.0,
    var lastChapterRead: Double = 0.0,
    var totalChapters: Long = 0L,
    var libraryId: Long? = null,
    var startedReadingDate: Long = 0L,
    var finishedReadingDate: Long = 0L,
    var privateTrack: Boolean = false,
)

data class CoreTrackSearch(
    val remoteId: Long,
    val title: String,
    val summary: String = "",
    val totalChapters: Long = 0L,
    val score: Double = -1.0,
    val coverUrl: String = "",
    val trackingUrl: String = "",
    val publishingStatus: String = "",
    val publishingType: String = "",
    val startDate: String = "",
    val authors: List<String> = emptyList(),
    val artists: List<String> = emptyList(),
)

data class CoreTrackMangaMetadata(
    val remoteId: Long,
    val title: String,
    val thumbnailUrl: String?,
    val description: String?,
    val authors: String?,
    val artists: String?,
)
