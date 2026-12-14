package rie_zel.komakit.plugin.host

import android.app.Application
import io.kotest.matchers.shouldBe
import io.mockk.mockk
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import tachiyomi.core.common.preference.InMemoryPreferenceStore

class PluginHostBundledSettingsTest {

    @Test
    fun `start pushes saved settings to active bundled plugin with SETTINGS capability`() = runBlocking {
        val app = mockk<Application>(relaxed = true)
        val prefs = InMemoryPreferenceStore()
        val host = PluginHost(app, prefs)

        val item = SettingItem.Text(key = "client_id", title = "Client ID", default = "")
        val id = "rie_zel.komakit.bundled.test"
        host.settingValue(id, item).set(SettingValue.Str("saved-client-id"))

        val pushed = CompletableDeferred<Map<String, SettingValue>>()
        val enabled = CompletableDeferred<Unit>()
        val descriptor = PluginDescriptor(
            id = id,
            name = "Test Bundled",
            capabilities = setOf(Capability.SETTINGS),
            enabledByDefault = true,
        )
        host.registerBundled(
            BundledPlugin(descriptor) {
                object : KomaKitPlugin, PluginSettingsProvider {
                    override val descriptor = descriptor
                    override val capabilities = PluginCapabilities(settings = this)

                    override suspend fun onEnable() {
                        enabled.complete(Unit)
                    }

                    override suspend fun settingsSchema() = SettingsSchema(listOf(item))

                    override suspend fun onSettingsChanged(values: Map<String, SettingValue>) {
                        pushed.complete(values)
                    }
                }
            },
        )

        host.isBundledActive(id) shouldBe true
        host.start()

        withTimeout(5_000) {
            enabled.await()
            val values = pushed.await()
            values["client_id"] shouldBe SettingValue.Str("saved-client-id")
        }
    }
}
