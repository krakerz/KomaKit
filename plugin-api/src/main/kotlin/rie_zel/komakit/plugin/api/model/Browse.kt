
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable

// Provisional until the browse/metadata plugins are shaped against real code.

@Serializable
data class EntrySummary(
    val mangaId: Long? = null,
    val sourceId: Long,
    val url: String,
    val title: String,
    val tags: List<String> = emptyList(),
    val contentType: ContentType,
)

@Serializable
data class EntryMetadata(
    val tags: List<String> = emptyList(),
    val nsfw: Boolean? = null,
    val rating: Double? = null,
    val extra: Map<String, String> = emptyMap(),
)
