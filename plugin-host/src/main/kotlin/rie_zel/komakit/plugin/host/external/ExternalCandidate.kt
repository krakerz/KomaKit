package rie_zel.komakit.plugin.host.external

import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginPlatform
import rie_zel.komakit.plugin.api.model.ContentType

/** What the manifest of an installed APK says about its plugin service (nothing was bound yet). */
data class ExternalCandidate(
    val packageName: String,
    val serviceClass: String,
    val label: String,
    val versionCode: Long,
    val signatureSha256: String?,
    /** Null when the meta-data is missing or unparseable. */
    val apiVersion: Int?,
    val capabilities: Set<Capability>,
    val contentTypes: Set<ContentType>,
    val description: String,
    val exported: Boolean,
    val versionName: String = "",
    val platforms: Set<PluginPlatform> = setOf(PluginPlatform.ANDROID),
)

interface PluginPackageScanner {
    fun scan(): List<ExternalCandidate>
}
