
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable

@Serializable
data class TranslationRequest(
    val texts: List<String>,
    val sourceLanguage: String? = null,
    val targetLanguage: String,
    val contentType: ContentType,
)

/** [texts] has the same size and order as the request. */
@Serializable
data class TranslationResponse(
    val texts: List<String>,
    val detectedSourceLanguage: String? = null,
)
