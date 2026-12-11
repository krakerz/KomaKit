package rie_zel.komakit.plugin.update

import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.network.parseAs
import kotlinx.serialization.json.Json
import rie_zel.komakit.plugin.host.PluginEntry
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.host.TrustState
import tachiyomi.data.release.GitHubAsset
import tachiyomi.data.release.GithubRelease

/** A plugin KomaKit knows where to update from. Host-side only, so a plugin can't point us at a download. */
data class KnownPluginRelease(
    val packageName: String,
    val repository: String,
    val assetPattern: Regex,
)

val KnownPluginReleases = listOf(
    KnownPluginRelease(
        packageName = "rie_zel.komakit.fukidashi",
        repository = "krakerz/Fukidashi-Server",
        assetPattern = Regex("^fukidashi-komakit-plugin-v.+-release\\.apk$"),
    ),
)

data class PluginUpdate(
    val packageName: String,
    val version: String,
    val versionCode: Long,
    val downloadUrl: String,
    val releaseLink: String,
)

class PluginUpdateChecker(
    private val network: NetworkHelper,
    private val json: Json,
) {

    /** The newer published release of a trusted external [entry], or null when up to date or not updatable. */
    suspend fun check(entry: PluginEntry): PluginUpdate? {
        val origin = entry.origin as? PluginOrigin.External ?: return null
        val known = knownRelease(entry) ?: return null

        val release = with(json) {
            network.client
                .newCall(GET("https://api.github.com/repos/${known.repository}/releases/latest"))
                .awaitSuccess()
                .parseAs<GithubRelease>()
        }
        return pickUpdate(release, known, origin)
    }
}

/** The release source of [entry] when it is a trusted external plugin KomaKit can update, else null. */
fun knownRelease(entry: PluginEntry): KnownPluginRelease? {
    val origin = entry.origin as? PluginOrigin.External ?: return null
    if (entry.trust != TrustState.TRUSTED) return null
    return KnownPluginReleases.firstOrNull { it.packageName == origin.packageName }
}

private val TagRegex = Regex("^v?(\\d+)\\.(\\d+)\\.(\\d+)$")

/** `v0.7.0` -> 700 (major * 10000 + minor * 100 + patch, the plugin's versionCode scheme); null if not `M.m.p`. */
fun parseTagVersionCode(tag: String): Long? {
    val (major, minor, patch) = TagRegex.matchEntire(tag.trim())?.destructured ?: return null
    val (m, n, p) = listOf(major, minor, patch).map { it.toLongOrNull() ?: return null }
    if (n >= 100 || p >= 100) return null
    return m * 10_000 + n * 100 + p
}

fun pickAsset(assets: List<GitHubAsset>, pattern: Regex): GitHubAsset? =
    assets.firstOrNull { pattern.matches(it.name) }

/** The update [release] offers over the installed [installed] plugin, or null. */
fun pickUpdate(release: GithubRelease, known: KnownPluginRelease, installed: PluginOrigin.External): PluginUpdate? {
    if (release.draft || release.preRelease) return null
    val code = parseTagVersionCode(release.version) ?: return null
    if (code <= installed.versionCode) return null
    val asset = pickAsset(release.assets, known.assetPattern) ?: return null
    return PluginUpdate(
        packageName = installed.packageName,
        version = release.version.removePrefix("v"),
        versionCode = code,
        downloadUrl = asset.downloadLink,
        releaseLink = release.releaseLink,
    )
}
