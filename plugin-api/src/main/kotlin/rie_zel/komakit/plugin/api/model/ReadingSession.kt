
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class SessionContext(
    val contentType: ContentType,
    val mangaId: Long,
    val chapterId: Long,
    val sourceId: Long,
    val mangaTitle: String,
    val chapterName: String,
    val chapterNumber: Double = -1.0,
    val coverUrl: String? = null,
    val incognito: Boolean = false,
)

@Serializable
sealed interface ReadingSessionEvent {
    val session: SessionContext

    @Serializable
    @SerialName("chapter_opened")
    data class ChapterOpened(override val session: SessionContext) : ReadingSessionEvent

    @Serializable
    @SerialName("page_changed")
    data class PageChanged(
        override val session: SessionContext,
        val pageIndex: Int,
        val pageCount: Int,
    ) : ReadingSessionEvent

    @Serializable
    @SerialName("chapter_closed")
    data class ChapterClosed(override val session: SessionContext) : ReadingSessionEvent
}
