
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.model.TranslationRequest
import rie_zel.komakit.plugin.api.model.TranslationResponse

interface TranslationProvider {
    /** Batched. Caching is the provider's job. */
    suspend fun translate(request: TranslationRequest): TranslationResponse
}
