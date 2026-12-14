package rie_zel.komakit.bundled.anilist

import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.ipc.KomaKitPluginService

class AnilistPluginService : KomaKitPluginService() {
    override fun createPlugin(): KomaKitPlugin = AnilistPlugin(applicationContext)
}
