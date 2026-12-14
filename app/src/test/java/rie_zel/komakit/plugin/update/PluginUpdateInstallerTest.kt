package rie_zel.komakit.plugin.update

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.host.PluginOrigin

class PluginUpdateInstallerTest {

    private val installed = PluginOrigin.External("rie_zel.komakit.fukidashi", "Svc", 600, "ABCD")
    private val update = PluginUpdate(installed.packageName, "0.7.0", 700, "https://x/apk", "https://x/r")

    private fun verify(
        pkg: String? = installed.packageName,
        code: Long = 700,
        sha: String? = "abcd",
    ) = verifyUpdate(pkg, code, sha, update, installed)

    @Test
    fun `matching package, newer code and same key passes`() {
        verify() shouldBe null
    }

    @Test
    fun `other package is rejected`() {
        verify(pkg = "evil.app") shouldBe PluginUpdateFailure.Rejected
        verify(pkg = null) shouldBe PluginUpdateFailure.Rejected
    }

    @Test
    fun `not newer is rejected`() {
        verify(code = 600) shouldBe PluginUpdateFailure.Rejected
    }

    @Test
    fun `other or missing signature is a mismatch`() {
        verify(sha = "ffff") shouldBe PluginUpdateFailure.SignatureMismatch
        verify(sha = null) shouldBe PluginUpdateFailure.SignatureMismatch
    }

    @Test
    fun `an installed plugin without a signature never matches`() {
        verifyUpdate("rie_zel.komakit.fukidashi", 700, "abcd", update, installed.copy(signatureSha256 = null)) shouldBe
            PluginUpdateFailure.SignatureMismatch
    }

    @Test
    fun `bundled plugin update checks against self signature`() {
        verifyUpdate("rie_zel.komakit.fukidashi", 700, "selfsha", update, PluginOrigin.Bundled, "SELFSHA") shouldBe null
        verifyUpdate("rie_zel.komakit.fukidashi", 700, "other", update, PluginOrigin.Bundled, "SELFSHA") shouldBe
            PluginUpdateFailure.SignatureMismatch
        verifyUpdate("rie_zel.komakit.fukidashi", 700, "selfsha", update, PluginOrigin.Bundled, null) shouldBe
            PluginUpdateFailure.SignatureMismatch
    }
}
