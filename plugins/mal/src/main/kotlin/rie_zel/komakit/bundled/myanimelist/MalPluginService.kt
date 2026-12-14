package rie_zel.komakit.bundled.myanimelist

import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.ipc.KomaKitPluginService

class MalPluginService : KomaKitPluginService() {
    override fun createPlugin(): KomaKitPlugin = MalPlugin(applicationContext)
}
