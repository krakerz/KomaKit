package rie_zel.komakit.plugin.host

import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.model.ContentType

/** One active plugin's implementation of capability [T]; calls on [api] may throw `PluginException`. */
data class PluginHandle<T>(val id: String, val descriptor: PluginDescriptor, val api: T)

/**
 * The active plugins that declare [capability] for [contentType] and actually fill its [slot].
 * [capabilitiesOf] resolves (and caches) the capabilities of an entry; it may return null.
 */
fun <T : Any> selectHandles(
    entries: List<PluginEntry>,
    capability: Capability,
    contentType: ContentType,
    slot: (PluginCapabilities) -> T?,
    capabilitiesOf: (PluginEntry) -> PluginCapabilities?,
): List<PluginHandle<T>> = entries.mapNotNull { entry ->
    if (!entry.isActive) return@mapNotNull null
    if (capability !in entry.descriptor.capabilities || !entry.descriptor.supports(contentType)) return@mapNotNull null
    val api = capabilitiesOf(entry)?.let(slot) ?: return@mapNotNull null
    PluginHandle(entry.id, entry.descriptor, api)
}
