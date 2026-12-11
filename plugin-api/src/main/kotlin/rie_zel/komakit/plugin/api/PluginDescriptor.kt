
package rie_zel.komakit.plugin.api

import kotlinx.serialization.Serializable
import rie_zel.komakit.plugin.api.model.ContentType

@Serializable
data class PluginDescriptor(
    val id: String,
    val name: String,
    val version: String = "",
    val description: String = "",
    val apiVersion: Int = PluginContract.API_VERSION,
    val capabilities: Set<Capability> = emptySet(),
    val contentTypes: Set<ContentType> = setOf(ContentType.MANGA, ContentType.WEBTOON),
    val enabledByDefault: Boolean = false,
) {
    fun supports(contentType: ContentType): Boolean = contentType in contentTypes
}
