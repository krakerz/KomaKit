package rie_zel.komakit.plugin.update

import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.network.parseAs
import eu.kanade.tachiyomi.plugin.bundled.BundledTrackerPlugins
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
    val tagPrefix: String = "",
    val bundledPluginId: String? = null,
    val bundledVersionCode: Long = 0L,
)

val KnownPluginReleases = listOf(
    KnownPluginRelease(
        packageName = "rie_zel.komakit.fukidashi",
        repository = "krakerz/Fukidashi-Server",
        assetPattern = Regex("^fukidashi-komakit-plugin-v.+-release\\.apk$"),
    ),
    KnownPluginRelease(
        packageName = "rie_zel.komakit.bundled.myanimelist",
        repository = "krakerz/KomaKit",
        assetPattern = Regex("^komakit-mal-v.+-release\\.apk$"),
        tagPrefix = "plugin-mal-v",
        bundledPluginId = BundledTrackerPlugins.MYANIMELIST_ID,
        bundledVersionCode = 100L,
    ),
    KnownPluginRelease(
        packageName = "rie_zel.komakit.bundled.anilist",
        repository = "krakerz/KomaKit",
        assetPattern = Regex("^komakit-anilist-v.+-release\\.apk$"),
        tagPrefix = "plugin-anilist-v",
        bundledPluginId = BundledTrackerPlugins.ANILIST_ID,
        bundledVersionCode = 100L,
    ),
)

data class PluginUpdate(
    val packageName: String,
    val version: String,
    val versionCode: Long,
    val downloadUrl: String,
    val releaseLink: String,
    val changelog: String = "",
)

data class PluginReleaseCheck(
    val latestVersion: String,
    val changelog: String,
    val releaseLink: String,
    val update: PluginUpdate?,
)

class PluginUpdateChecker(
    private val network: NetworkHelper,
    private val json: Json,
) {

    /** The newer published release of a trusted external [entry], or null when up to date or not updatable. */
    suspend fun check(entry: PluginEntry): PluginUpdate? = checkRelease(entry)?.update

    /** Fetches the latest release metadata (including changelog) and optional [PluginUpdate] for [entry]. */
    suspend fun checkRelease(entry: PluginEntry): PluginReleaseCheck? {
        val known = knownRelease(entry) ?: return null

        val release = with(json) {
            if (known.tagPrefix.isEmpty()) {
                network.client
                    .newCall(GET("https://api.github.com/repos/${known.repository}/releases/latest"))
                    .awaitSuccess()
                    .parseAs<GithubRelease>()
            } else {
                network.client
                    .newCall(GET("https://api.github.com/repos/${known.repository}/releases?per_page=100"))
                    .awaitSuccess()
                    .parseAs<List<GithubRelease>>()
                    .let { pickRelease(it, known) }
                    ?: return null
            }
        }
        return PluginReleaseCheck(
            latestVersion = release.version.removePrefix(known.tagPrefix).removePrefix("v"),
            changelog = release.info.trim(),
            releaseLink = release.releaseLink,
            update = pickUpdate(release, known, entry.origin),
        )
    }
}

/** The release source of [entry] when it is an updatable bundled or trusted external plugin, else null. */
fun knownRelease(entry: PluginEntry): KnownPluginRelease? = when (val origin = entry.origin) {
    PluginOrigin.Bundled -> KnownPluginReleases.firstOrNull { it.bundledPluginId == entry.id }
    is PluginOrigin.External -> {
        if (entry.trust != TrustState.TRUSTED) {
            null
        } else {
            KnownPluginReleases.firstOrNull { it.packageName == origin.packageName }
        }
    }
}

private val TagRegex = Regex("^v?(\\d+)\\.(\\d+)\\.(\\d+)$")

/** `v0.7.0` -> 700 (major * 10000 + minor * 100 + patch, the plugin's versionCode scheme); null if not `M.m.p`. */
fun parseTagVersionCode(tag: String, tagPrefix: String = ""): Long? {
    val stripped = if (tagPrefix.isNotEmpty()) {
        if (!tag.trim().startsWith(tagPrefix)) return null
        tag.trim().removePrefix(tagPrefix)
    } else {
        tag.trim()
    }
    val (major, minor, patch) = TagRegex.matchEntire(stripped)?.destructured ?: return null
    val (m, n, p) = listOf(major, minor, patch).map { it.toLongOrNull() ?: return null }
    if (n >= 100 || p >= 100) return null
    return m * 10_000 + n * 100 + p
}

fun pickAsset(assets: List<GitHubAsset>, pattern: Regex): GitHubAsset? =
    assets.firstOrNull { pattern.matches(it.name) }

/** The highest published version of [known] in [releases], ignoring the app's and other plugins' releases. */
fun pickRelease(releases: List<GithubRelease>, known: KnownPluginRelease): GithubRelease? =
    releases
        .filter { !it.draft && !it.preRelease && parseTagVersionCode(it.version, known.tagPrefix) != null }
        .maxByOrNull { parseTagVersionCode(it.version, known.tagPrefix)!! }

/** The update [release] offers over the installed [installed] plugin, or null. */
fun pickUpdate(release: GithubRelease, known: KnownPluginRelease, installed: PluginOrigin): PluginUpdate? {
    if (release.draft || release.preRelease) return null
    val installedCode = when (installed) {
        is PluginOrigin.External -> installed.versionCode
        PluginOrigin.Bundled -> known.bundledVersionCode
    }
    val code = parseTagVersionCode(release.version, known.tagPrefix) ?: return null
    if (code <= installedCode) return null
    val asset = pickAsset(release.assets, known.assetPattern) ?: return null
    return PluginUpdate(
        packageName = known.packageName,
        version = release.version.removePrefix(known.tagPrefix).removePrefix("v"),
        versionCode = code,
        downloadUrl = asset.downloadLink,
        releaseLink = release.releaseLink,
        changelog = release.info.trim(),
    )
}
