
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable

@Serializable
data class PageContext(
    val contentType: ContentType,
    val mangaId: Long,
    val chapterId: Long,
    val sourceId: Long,
    val pageIndex: Int,
    val pageCount: Int = 0,
    val imageUrl: String? = null,
    val imageWidth: Int = 0,
    val imageHeight: Int = 0,
    val sourceLanguage: String? = null,
) {
    val pageKey: String get() = "$chapterId:$pageIndex"
}
