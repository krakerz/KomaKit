
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable

// Provisional until the tracker plugin is shaped against real code.

@Serializable
data class TrackSearchResult(
    val remoteId: String,
    val title: String,
    val coverUrl: String? = null,
    val summary: String? = null,
    val totalUnits: Int = 0,
)

@Serializable
data class TrackEntryRef(
    val mangaId: Long,
    val title: String,
    val contentType: ContentType,
)

@Serializable
data class TrackStatus(
    val remoteId: String,
    val status: String,
    val progress: Double,
    val score: Double? = null,
)

@Serializable
data class TrackProgress(
    val progress: Double,
    val status: String? = null,
    val score: Double? = null,
)

@Serializable
data class AuthSpec(
    val kind: AuthKind,
    val url: String? = null,
)

@Serializable
enum class AuthKind { NONE, OAUTH, CREDENTIALS }
