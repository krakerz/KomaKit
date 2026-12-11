
package rie_zel.komakit.plugin.api

import rie_zel.komakit.plugin.api.capability.BrowseFeaturePlugin
import rie_zel.komakit.plugin.api.capability.MetadataHook
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.capability.ReadingSessionHook
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.api.capability.TranslationProvider

/** The one plugin contract: bundled plugins implement it in-process, external ones inside a service. */
interface KomaKitPlugin {
    val descriptor: PluginDescriptor
    val capabilities: PluginCapabilities

    suspend fun onEnable() {}

    suspend fun onDisable() {}
}

/** One nullable slot per capability; a null slot means the plugin does not offer it. */
@OptIn(ProvisionalPluginApi::class)
data class PluginCapabilities(
    val readerOverlay: ReaderOverlayPlugin? = null,
    val readerAction: ReaderActionPlugin? = null,
    val readingSession: ReadingSessionHook? = null,
    val tracker: TrackerPlugin? = null,
    val browseFeature: BrowseFeaturePlugin? = null,
    val metadata: MetadataHook? = null,
    val settings: PluginSettingsProvider? = null,
    val translation: TranslationProvider? = null,
) {
    fun declared(): Set<Capability> = buildSet {
        if (readerOverlay != null) add(Capability.READER_OVERLAY)
        if (readerAction != null) add(Capability.READER_ACTION)
        if (readingSession != null) add(Capability.READING_SESSION)
        if (tracker != null) add(Capability.TRACKER)
        if (browseFeature != null) add(Capability.BROWSE_FEATURE)
        if (metadata != null) add(Capability.METADATA)
        if (settings != null) add(Capability.SETTINGS)
        if (translation != null) add(Capability.TRANSLATION)
    }
}
