package eu.kanade.presentation.more.settings.screen.plugins

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingOption
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.host.PluginEntry
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.host.PluginStatus
import rie_zel.komakit.plugin.host.TrustState

class PluginsUiMappingTest {

    private fun entry(
        origin: PluginOrigin = PluginOrigin.Bundled,
        trust: TrustState = TrustState.NOT_REQUIRED,
        status: PluginStatus = PluginStatus.Ready,
        capabilities: Set<Capability> = setOf(Capability.READER_OVERLAY, Capability.SETTINGS),
        enabled: Boolean = true,
    ) = PluginEntry(
        PluginDescriptor(id = "p", name = "Plugin", version = "2", description = "d", capabilities = capabilities),
        origin,
        enabled,
        trust,
        status,
    )

    private fun row(trust: TrustState = TrustState.NOT_REQUIRED, status: PluginStatus = PluginStatus.Ready) =
        entry(trust = trust, status = status).toRowUi()

    @Test
    fun `bundled plugin maps without package or signer`() {
        val row = entry().toRowUi()

        row.origin shouldBe PluginOriginUi.BUNDLED
        row.packageName shouldBe null
        row.signerFingerprint shouldBe null
        row.hasSettings shouldBe true
        row.isActive shouldBe true
        row.name shouldBe "Plugin"
        row.version shouldBe "2"
    }

    @Test
    fun `external plugin maps package and formatted signer`() {
        val row = entry(
            origin = PluginOrigin.External("a.b.c", "a.b.c.Service", 3, "abcdef0123"),
            trust = TrustState.UNTRUSTED,
            capabilities = setOf(Capability.READER_ACTION),
        ).toRowUi()

        row.origin shouldBe PluginOriginUi.EXTERNAL
        row.packageName shouldBe "a.b.c"
        row.signerFingerprint shouldBe "AB:CD:EF:01:23"
        row.hasSettings shouldBe false
        row.isActive shouldBe false
    }

    @Test
    fun `fingerprint formatting`() {
        formatFingerprint(null) shouldBe null
        formatFingerprint("") shouldBe null
        formatFingerprint("0a1b") shouldBe "0A:1B"
    }

    @Test
    fun `enable action table`() {
        enableAction(row(), true) shouldBe EnableAction.ENABLE
        enableAction(row(), false) shouldBe EnableAction.DISABLE
        enableAction(row(trust = TrustState.TRUSTED), true) shouldBe EnableAction.ENABLE
        enableAction(row(trust = TrustState.UNTRUSTED), true) shouldBe EnableAction.ASK_TRUST
        enableAction(row(trust = TrustState.UNTRUSTED), false) shouldBe EnableAction.DISABLE
        enableAction(row(status = PluginStatus.Incompatible("old")), true) shouldBe EnableAction.BLOCKED
        enableAction(row(status = PluginStatus.Error("boom")), true) shouldBe EnableAction.BLOCKED
        enableAction(row(status = PluginStatus.Error("boom")), false) shouldBe EnableAction.DISABLE
    }

    private val slider = SettingItem.Slider("s", "S", min = 0.5f, max = 2f, step = 0.1f, default = 1f)

    @Test
    fun `slider values are clamped and snapped to the step`() {
        snapSlider(0.1f, slider) shouldBe 0.5f
        snapSlider(9f, slider) shouldBe 2f
        snapSlider(1.04f, slider) shouldBe 1.0f
        snapSlider(1.26f, slider) shouldBe 1.3f
    }

    private val choice = SettingItem.Choice(
        "c",
        "C",
        options = listOf(SettingOption("a", "A"), SettingOption("b", "B")),
        default = "a",
    )

    @Test
    fun `choice falls back to the default for unknown values`() {
        choiceValue(SettingValue.Str("b"), choice) shouldBe "b"
        choiceValue(SettingValue.Str("zzz"), choice) shouldBe "a"
        choiceValue(SettingValue.Bool(true), choice) shouldBe "a"
        choiceValue(null, choice) shouldBe "a"
    }

    @Test
    fun `default value per item kind`() {
        SettingItem.Header("h").defaultValue() shouldBe null
        SettingItem.Toggle("t", "T", default = true).defaultValue() shouldBe SettingValue.Bool(true)
        SettingItem.Text("x", "X", default = "hi").defaultValue() shouldBe SettingValue.Str("hi")
        choice.defaultValue() shouldBe SettingValue.Str("a")
        slider.defaultValue() shouldBe SettingValue.Num(1.0)
    }
}
