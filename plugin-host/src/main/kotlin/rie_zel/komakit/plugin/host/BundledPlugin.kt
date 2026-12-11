package rie_zel.komakit.plugin.host

import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginDescriptor

/** A plugin compiled into the app; its id is `rie_zel.komakit.bundled.<name>`. */
class BundledPlugin(val descriptor: PluginDescriptor, factory: () -> KomaKitPlugin) {
    private val lazyInstance = lazy(factory)

    val instance: KomaKitPlugin by lazyInstance

    val isCreated: Boolean get() = lazyInstance.isInitialized()
}
