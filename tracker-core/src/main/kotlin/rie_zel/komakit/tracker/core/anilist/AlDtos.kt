package rie_zel.komakit.tracker.core.anilist

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import rie_zel.komakit.tracker.core.htmlDecode
import rie_zel.komakit.tracker.core.model.CoreTrack
import rie_zel.komakit.tracker.core.model.CoreTrackSearch
import java.text.SimpleDateFormat
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale

@Serializable
data class ALOAuth(
    @SerialName("access_token")
    val accessToken: String,
    @SerialName("token_type")
    val tokenType: String,
    val expires: Long,
    @SerialName("expires_in")
    val expiresIn: Long,
)

fun ALOAuth.isExpired(): Boolean = System.currentTimeMillis() > expires

@Serializable
data class ALAddMangaResult(
    val data: ALAddMangaData,
)

@Serializable
data class ALAddMangaData(
    @SerialName("SaveMediaListEntry")
    val entry: ALAddMangaEntry,
)

@Serializable
data class ALAddMangaEntry(
    val id: Long,
)

@Serializable
data class ALError(
    val errors: List<ALErrorItem>? = null,
)

@Serializable
data class ALErrorItem(
    val message: String,
    val status: Int? = null,
)

@Serializable
data class ALFuzzyDate(
    val year: Int?,
    val month: Int?,
    val day: Int?,
) {
    fun toEpochMilli(): Long = try {
        LocalDate.of(year!!, month!!, day!!)
            .atStartOfDay(ZoneId.systemDefault())
            .toInstant()
            .toEpochMilli()
    } catch (_: Exception) {
        0L
    }
}

@Serializable
data class ALSearchItem(
    val id: Long,
    val title: ALItemTitle,
    val coverImage: ItemCover,
    val description: String?,
    val format: String?,
    val status: String?,
    val startDate: ALFuzzyDate,
    val chapters: Long?,
    val averageScore: Int?,
    val staff: ALStaff = ALStaff(emptyList()),
) {
    fun toALManga(): ALManga = ALManga(
        remoteId = id,
        title = title.userPreferred,
        imageUrl = coverImage.large,
        description = description,
        format = format?.replace("_", "-") ?: "",
        publishingStatus = status ?: "",
        startDateFuzzy = startDate.toEpochMilli(),
        totalChapters = chapters ?: 0,
        averageScore = averageScore ?: -1,
        staff = staff,
    )
}

@Serializable
data class ALItemTitle(
    val userPreferred: String,
)

@Serializable
data class ItemCover(
    val large: String,
)

@Serializable
data class ALStaff(
    val edges: List<ALEdge>,
)

@Serializable
data class ALEdge(
    val role: String,
    val node: ALStaffNode,
)

@Serializable
data class ALStaffNode(
    val name: ALStaffName,
)

@Serializable
data class ALStaffName(
    val userPreferred: String?,
    val native: String?,
    val full: String?,
) {
    operator fun invoke(): String? = userPreferred ?: full ?: native
}

data class ALManga(
    val remoteId: Long,
    val title: String,
    val imageUrl: String,
    val description: String?,
    val format: String,
    val publishingStatus: String,
    val startDateFuzzy: Long,
    val totalChapters: Long,
    val averageScore: Int,
    val staff: ALStaff,
) {
    fun toCoreTrackSearch(): CoreTrackSearch {
        val startDate = if (startDateFuzzy != 0L) {
            try {
                SimpleDateFormat("yyyy-MM-dd", Locale.US).format(startDateFuzzy)
            } catch (_: IllegalArgumentException) {
                ""
            }
        } else {
            ""
        }
        val authors = mutableListOf<String>()
        val artists = mutableListOf<String>()
        staff.edges.forEach { edge ->
            val name = edge.node.name() ?: return@forEach
            if ("Story" in edge.role) authors += name
            if ("Art" in edge.role) artists += name
        }
        return CoreTrackSearch(
            remoteId = remoteId,
            title = title,
            totalChapters = totalChapters,
            coverUrl = imageUrl,
            summary = description?.htmlDecode() ?: "",
            score = averageScore.toDouble(),
            trackingUrl = AlApi.mangaUrl(remoteId),
            publishingStatus = publishingStatus,
            publishingType = format,
            startDate = startDate,
            authors = authors,
            artists = artists,
        )
    }
}

data class ALUserManga(
    val libraryId: Long,
    val listStatus: String,
    val scoreRaw: Int,
    val chaptersRead: Int,
    val startDateFuzzy: Long,
    val completedDateFuzzy: Long,
    val manga: ALManga,
    val private: Boolean,
) {
    fun toCoreTrack(): CoreTrack = CoreTrack(
        remoteId = manga.remoteId,
        title = manga.title,
        status = AlConstants.fromApiStatus(listStatus),
        score = scoreRaw.toDouble(),
        startedReadingDate = startDateFuzzy,
        finishedReadingDate = completedDateFuzzy,
        lastChapterRead = chaptersRead.toDouble(),
        libraryId = libraryId,
        totalChapters = manga.totalChapters,
        privateTrack = private,
    )
}

@Serializable
data class ALMangaMetadata(
    val data: ALMangaMetadataData,
)

@Serializable
data class ALMangaMetadataData(
    @SerialName("Media")
    val media: ALMangaMetadataMedia,
)

@Serializable
data class ALMangaMetadataMedia(
    val id: Long,
    val title: ALItemTitle,
    val coverImage: ItemCover,
    val description: String?,
    val staff: ALStaff,
)

@Serializable
data class ALSearchResult(
    val data: ALSearchPage,
)

@Serializable
data class ALSearchPage(
    @SerialName("Page")
    val page: ALSearchMedia,
)

@Serializable
data class ALSearchMedia(
    val media: List<ALSearchItem>,
)

@Serializable
data class ALIdSearchResult(
    val data: ALIdSearchMedia,
)

@Serializable
data class ALIdSearchMedia(
    @SerialName("Media")
    val media: ALSearchItem,
)

@Serializable
data class ALCurrentUserResult(
    val data: ALUserViewer,
)

@Serializable
data class ALUserViewer(
    @SerialName("Viewer")
    val viewer: ALUserViewerData,
)

@Serializable
data class ALUserViewerData(
    val id: Int,
    val mediaListOptions: ALUserListOptions,
)

@Serializable
data class ALUserListOptions(
    val scoreFormat: String,
)

@Serializable
data class ALUserListMangaQueryResult(
    val data: ALUserListMangaPage,
)

@Serializable
data class ALUserListMangaPage(
    @SerialName("Page")
    val page: ALUserListMediaList,
)

@Serializable
data class ALUserListMediaList(
    val mediaList: List<ALUserListItem>,
)

@Serializable
data class ALUserListItem(
    val id: Long,
    val status: String,
    val scoreRaw: Int,
    val progress: Int,
    val startedAt: ALFuzzyDate,
    val completedAt: ALFuzzyDate,
    val media: ALSearchItem,
    val private: Boolean,
) {
    fun toALUserManga(): ALUserManga = ALUserManga(
        libraryId = id,
        listStatus = status,
        scoreRaw = scoreRaw,
        chaptersRead = progress,
        startDateFuzzy = startedAt.toEpochMilli(),
        completedDateFuzzy = completedAt.toEpochMilli(),
        manga = media.toALManga(),
        private = private,
    )
}
