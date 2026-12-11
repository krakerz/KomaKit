package rie_zel.komakit.plugin.host

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.host.external.parseCapabilities
import rie_zel.komakit.plugin.host.external.parseContentTypes

class ManifestMetaParsingTest {

    @Test
    fun `capabilities ignore unknown names and whitespace`() {
        parseCapabilities(" reader_overlay, translation ,future_thing,,") shouldBe
            setOf(Capability.READER_OVERLAY, Capability.TRANSLATION)
        parseCapabilities(null) shouldBe emptySet()
        parseCapabilities("") shouldBe emptySet()
    }

    @Test
    fun `content types default to manga and webtoon`() {
        val default = setOf(ContentType.MANGA, ContentType.WEBTOON)
        parseContentTypes(null) shouldBe default
        parseContentTypes("") shouldBe default
        parseContentTypes("comic") shouldBe default
        parseContentTypes("novel, comic") shouldBe setOf(ContentType.NOVEL)
    }
}
