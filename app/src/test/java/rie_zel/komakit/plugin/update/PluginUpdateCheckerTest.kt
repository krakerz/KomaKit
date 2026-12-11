package rie_zel.komakit.plugin.update

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.host.PluginOrigin
import tachiyomi.data.release.GitHubAsset
import tachiyomi.data.release.GithubRelease

class PluginUpdateCheckerTest {

    private val pattern = KnownPluginReleases.first().assetPattern

    @Test
    fun `tag maps to the version code`() {
        parseTagVersionCode("v0.7.0") shouldBe 700L
        parseTagVersionCode("0.12.3") shouldBe 1203L
        parseTagVersionCode("v1.2.3") shouldBe 10203L
    }

    @Test
    fun `malformed tags give null`() {
        parseTagVersionCode("v1.2") shouldBe null
        parseTagVersionCode("garbage") shouldBe null
        parseTagVersionCode("v0.7.0-beta") shouldBe null
        parseTagVersionCode("v0.100.0") shouldBe null
        parseTagVersionCode("") shouldBe null
    }

    @Test
    fun `picks the matching asset only`() {
        val apk = GitHubAsset("fukidashi-komakit-plugin-v0.7.0-release.apk", "https://x/apk")
        val assets = listOf(
            GitHubAsset("fukidashi-server-linux.tar.gz", "https://x/tar"),
            GitHubAsset("fukidashi-komakit-plugin-v0.7.0-release-unsigned.apk", "https://x/unsigned"),
            apk,
        )
        pickAsset(assets, pattern) shouldBe apk
        pickAsset(assets.dropLast(1), pattern) shouldBe null
        pickAsset(emptyList(), pattern) shouldBe null
    }

    private val known = KnownPluginReleases.first()
    private val apkAsset = GitHubAsset("fukidashi-komakit-plugin-v0.7.0-release.apk", "https://x/apk")

    private fun release(tag: String, assets: List<GitHubAsset> = listOf(apkAsset)) =
        GithubRelease(tag, "notes", "https://x/release", assets)

    private fun installed(code: Long) = PluginOrigin.External(known.packageName, "Svc", code, "abc")

    @Test
    fun `newer release gives an update`() {
        val update = pickUpdate(release("v0.7.0"), known, installed(600))
        update?.version shouldBe "0.7.0"
        update?.versionCode shouldBe 700L
        update?.downloadUrl shouldBe "https://x/apk"
    }

    @Test
    fun `equal or older release gives no update`() {
        pickUpdate(release("v0.7.0"), known, installed(700)) shouldBe null
        pickUpdate(release("v0.6.0"), known, installed(700)) shouldBe null
    }

    @Test
    fun `no matching asset or draft gives no update`() {
        pickUpdate(release("v0.7.0", emptyList()), known, installed(600)) shouldBe null
        pickUpdate(release("v0.7.0").copy(draft = true), known, installed(600)) shouldBe null
        pickUpdate(release("v0.7.0").copy(preRelease = true), known, installed(600)) shouldBe null
    }
}
