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

    @Test
    fun `tagPrefix release updates bundled plugin`() {
        val prefixed = KnownPluginRelease(
            packageName = "rie_zel.komakit.bundled.myanimelist",
            repository = "krakerz/KomaKit",
            assetPattern = Regex("^komakit-mal-v.+-release\\.apk$"),
            tagPrefix = "plugin-mal-v",
            bundledPluginId = "rie_zel.komakit.bundled.myanimelist",
            bundledVersionCode = 100L,
        )
        val rel = GithubRelease(
            version = "plugin-mal-v0.2.0",
            info = "notes",
            releaseLink = "https://x/r",
            assets = listOf(GitHubAsset("komakit-mal-v0.2.0-release.apk", "https://x/mal.apk")),
            draft = false,
            preRelease = false,
        )
        val update = pickUpdate(rel, prefixed, PluginOrigin.Bundled)
        update?.version shouldBe "0.2.0"
        update?.versionCode shouldBe 200L
        update?.packageName shouldBe "rie_zel.komakit.bundled.myanimelist"
        pickUpdate(rel.copy(version = "plugin-mal-v0.1.0"), prefixed, PluginOrigin.Bundled) shouldBe null
        pickUpdate(rel.copy(version = "v0.2.0"), prefixed, PluginOrigin.Bundled) shouldBe null
    }

    @Test
    fun `each plugin only finds the highest version of its own tag`() {
        val releases = listOf(
            release("v9.0.0"),
            release("desktop-v8.0.0"),
            release("plugin-anilist-v0.3.0"),
            release("plugin-mal-v0.2.0"),
            release("plugin-mal-v0.10.0"),
            release("plugin-mal-v0.11.0").copy(preRelease = true),
            release("plugin-mal-v0.12.0").copy(draft = true),
            release("plugin-mal-vnext"),
        )
        val mal = KnownPluginReleases.single { it.tagPrefix == "plugin-mal-v" }
        val anilist = KnownPluginReleases.single { it.tagPrefix == "plugin-anilist-v" }

        pickRelease(releases, mal)?.version shouldBe "plugin-mal-v0.10.0"
        pickRelease(releases, anilist)?.version shouldBe "plugin-anilist-v0.3.0"
        pickRelease(releases.take(2), mal) shouldBe null
    }
}
