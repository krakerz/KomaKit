package rie_zel.komakit.desktop.plugin

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.Request

data class KnownDesktopPluginRelease(
    val packageName: String,
    val repository: String,
    val assetPattern: Regex,
    val tagPrefix: String = "",
)

val KnownDesktopPluginReleases = listOf(
    KnownDesktopPluginRelease(
        packageName = "rie_zel.komakit.fukidashi",
        repository = "krakerz/Fukidashi-Server",
        assetPattern = Regex("^fukidashi-komakit-plugin-v.+-release\\.apk$"),
    ),
)

@Serializable
data class DesktopPluginReleaseCheck(
    val supported: Boolean = true,
    val latestVersion: String = "",
    val changelog: String = "",
    val releaseUrl: String = "",
    val hasUpdate: Boolean = false,
    val downloadUrl: String? = null,
    val assetName: String? = null,
)

class DesktopPluginUpdateChecker(
    private val networkClient: OkHttpClient,
    private val json: Json = Json { ignoreUnknownKeys = true },
) {
    fun isUpdatable(packageName: String): Boolean =
        KnownDesktopPluginReleases.any { it.packageName == packageName }

    suspend fun checkUpdate(
        packageName: String,
        installedVersionCode: Long,
        apiBaseUrl: String = DEFAULT_API_BASE_URL,
    ): DesktopPluginReleaseCheck = withContext(Dispatchers.IO) {
        val known = KnownDesktopPluginReleases.firstOrNull { it.packageName == packageName }
            ?: return@withContext DesktopPluginReleaseCheck(supported = false)

        val base = apiBaseUrl.trimEnd('/')
        val url = if (known.tagPrefix.isEmpty()) {
            "$base/repos/${known.repository}/releases/latest"
        } else {
            "$base/repos/${known.repository}/releases?per_page=20"
        }

        val request = Request.Builder()
            .url(url)
            .header("Accept", "application/vnd.github+json")
            .build()

        val body = networkClient.newCall(request).execute().use { resp ->
            if (!resp.isSuccessful) {
                error("Update check failed: HTTP ${resp.code} for ${known.repository}")
            }
            resp.body.string()
        }

        val releaseObj = if (known.tagPrefix.isEmpty()) {
            json.parseToJsonElement(body).jsonObject
        } else {
            json.parseToJsonElement(body).jsonArray
                .map { it.jsonObject }
                .firstOrNull { obj ->
                    val draft = obj["draft"]?.jsonPrimitive?.booleanOrNull ?: false
                    val prerelease = obj["prerelease"]?.jsonPrimitive?.booleanOrNull ?: false
                    val tag = obj["tag_name"]?.jsonPrimitive?.content.orEmpty()
                    !draft && !prerelease && tag.startsWith(known.tagPrefix)
                }
                ?: return@withContext DesktopPluginReleaseCheck(supported = true)
        }

        val draft = releaseObj["draft"]?.jsonPrimitive?.booleanOrNull ?: false
        val prerelease = releaseObj["prerelease"]?.jsonPrimitive?.booleanOrNull ?: false
        val tagName = releaseObj["tag_name"]?.jsonPrimitive?.content.orEmpty()
        val latestVersion = tagName.removePrefix(known.tagPrefix).removePrefix("v")
        val changelog = releaseObj["body"]?.jsonPrimitive?.content.orEmpty().trim()
        val releaseUrl = releaseObj["html_url"]?.jsonPrimitive?.content.orEmpty()

        val remoteCode = parseTagVersionCode(latestVersion)
        val matchedAsset = releaseObj["assets"]?.jsonArray
            ?.mapNotNull { it as? JsonObject }
            ?.firstOrNull { assetObj ->
                val name = assetObj["name"]?.jsonPrimitive?.content.orEmpty()
                known.assetPattern.matches(name)
            }

        val assetName = matchedAsset?.get("name")?.jsonPrimitive?.content
        val downloadUrl = matchedAsset?.get("browser_download_url")?.jsonPrimitive?.content
        val hasUpdate = !draft &&
            !prerelease &&
            remoteCode != null &&
            remoteCode > installedVersionCode &&
            matchedAsset != null &&
            !downloadUrl.isNullOrBlank()

        DesktopPluginReleaseCheck(
            supported = true,
            latestVersion = latestVersion,
            changelog = changelog,
            releaseUrl = releaseUrl,
            hasUpdate = hasUpdate,
            downloadUrl = if (hasUpdate) downloadUrl else null,
            assetName = if (hasUpdate) assetName else null,
        )
    }

    companion object {
        const val DEFAULT_API_BASE_URL = "https://api.github.com"

        private val TagRegex = Regex("^v?(\\d+)\\.(\\d+)\\.(\\d+)$")

        fun parseTagVersionCode(tag: String): Long? {
            val trimmed = tag.trim()
            val (majorStr, minorStr, patchStr) = TagRegex.matchEntire(trimmed)?.destructured ?: return null
            val major = majorStr.toLongOrNull() ?: return null
            val minor = minorStr.toLongOrNull() ?: return null
            val patch = patchStr.toLongOrNull() ?: return null
            if (major < 0 || minor !in 0..99 || patch !in 0..99) return null
            return major * 10_000L + minor * 100L + patch
        }
    }
}
