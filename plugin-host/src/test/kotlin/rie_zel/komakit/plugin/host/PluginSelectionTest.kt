package rie_zel.komakit.plugin.host

import io.kotest.matchers.collections.shouldBeEmpty
import io.kotest.matchers.shouldBe
import io.mockk.mockk
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.model.ContentType

class PluginSelectionTest {

    private val overlay = mockk<ReaderOverlayPlugin>()
    private val withOverlay = PluginCapabilities(readerOverlay = overlay)

    private fun entry(
        id: String,
        capabilities: Set<Capability> = setOf(Capability.READER_OVERLAY),
        contentTypes: Set<ContentType> = setOf(ContentType.MANGA),
        enabled: Boolean = true,
        trust: TrustState = TrustState.NOT_REQUIRED,
        status: PluginStatus = PluginStatus.Ready,
    ) = PluginEntry(descriptor(id, capabilities = capabilities, contentTypes = contentTypes), PluginOrigin.Bundled, enabled, trust, status)

    private fun select(vararg entries: PluginEntry, contentType: ContentType = ContentType.MANGA) =
        selectHandles(entries.toList(), Capability.READER_OVERLAY, contentType, { it.readerOverlay }) { withOverlay }

    @Test
    fun `picks active plugins that declare the capability for the content type`() {
        val handles = select(entry("a"), entry("b"))

        handles.map { it.id } shouldBe listOf("a", "b")
        handles.first().api shouldBe overlay
    }

    @Test
    fun `skips inactive plugins`() {
        select(
            entry("disabled", enabled = false),
            entry("untrusted", trust = TrustState.UNTRUSTED),
            entry("broken", status = PluginStatus.Error("x")),
        ).shouldBeEmpty()
    }

    @Test
    fun `filters by content type`() {
        select(entry("manga-only"), contentType = ContentType.NOVEL).shouldBeEmpty()
        select(entry("novel", contentTypes = setOf(ContentType.NOVEL)), contentType = ContentType.NOVEL)
            .map { it.id } shouldBe listOf("novel")
    }

    @Test
    fun `skips plugins that do not declare the capability or leave the slot empty`() {
        select(entry("undeclared", capabilities = setOf(Capability.TRANSLATION))).shouldBeEmpty()

        selectHandles(
            listOf(entry("empty")),
            Capability.READER_OVERLAY,
            ContentType.MANGA,
            { it.readerOverlay },
        ) { PluginCapabilities() }.shouldBeEmpty()
        selectHandles(
            listOf(entry("unresolved")),
            Capability.READER_OVERLAY,
            ContentType.MANGA,
            { it.readerOverlay },
        ) { null }.shouldBeEmpty()
    }
}
