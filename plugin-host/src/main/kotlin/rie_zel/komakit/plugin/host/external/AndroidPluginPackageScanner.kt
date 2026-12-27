package rie_zel.komakit.plugin.host.external

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Bundle
import androidx.core.content.pm.PackageInfoCompat
import eu.kanade.tachiyomi.util.lang.Hash
import logcat.LogPriority
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginPlatform
import rie_zel.komakit.plugin.api.model.ContentType
import tachiyomi.core.common.util.system.logcat

class AndroidPluginPackageScanner(private val context: Context) : PluginPackageScanner {

    override fun scan(): List<ExternalCandidate> {
        val pm = context.packageManager
        val intent = Intent(PluginContract.ACTION_BIND)
        val services = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.queryIntentServices(intent, PackageManager.ResolveInfoFlags.of(PackageManager.GET_META_DATA.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.queryIntentServices(intent, PackageManager.GET_META_DATA)
        }
        return services
            .mapNotNull { it.serviceInfo }
            .filter { it.packageName != context.packageName }
            .groupBy { it.packageName }
            .mapNotNull { (packageName, infos) ->
                val sorted = infos.sortedBy { it.name }
                if (sorted.size > 1) {
                    logcat(LogPriority.WARN) {
                        "Plugin package $packageName declares ${sorted.size} services, using ${sorted.first().name}"
                    }
                }
                try {
                    toCandidate(pm, sorted.first())
                } catch (e: PackageManager.NameNotFoundException) {
                    logcat(LogPriority.WARN, e) { "Plugin package $packageName vanished while scanning" }
                    null
                }
            }
    }

    private fun toCandidate(pm: PackageManager, service: ServiceInfo): ExternalCandidate {
        val packageInfo = getPackageInfo(pm, service.packageName)
        val meta = service.metaData
        return ExternalCandidate(
            packageName = service.packageName,
            serviceClass = service.name,
            label = service.applicationInfo?.loadLabel(pm)?.toString().orEmpty().ifBlank { service.packageName },
            versionCode = PackageInfoCompat.getLongVersionCode(packageInfo),
            signatureSha256 = signatureSha256(packageInfo),
            apiVersion = meta.readApiVersion(),
            capabilities = parseCapabilities(meta?.getString(PluginContract.META_CAPABILITIES)),
            contentTypes = parseContentTypes(meta?.getString(PluginContract.META_CONTENT_TYPES)),
            description = meta?.getString(PluginContract.META_DESCRIPTION).orEmpty(),
            exported = service.exported,
            versionName = packageInfo.versionName.orEmpty(),
            platforms = parsePlatforms(meta?.getString(PluginContract.META_PLATFORMS)),
        )
    }

    private fun Bundle?.readApiVersion(): Int? {
        if (this == null || !containsKey(PluginContract.META_API_VERSION)) return null
        val asInt = getInt(PluginContract.META_API_VERSION, Int.MIN_VALUE)
        return if (asInt != Int.MIN_VALUE) asInt else getString(PluginContract.META_API_VERSION)?.toIntOrNull()
    }

    private fun getPackageInfo(pm: PackageManager, packageName: String): PackageInfo {
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            @Suppress("DEPRECATION")
            PackageManager.GET_SIGNATURES
        }
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(packageName, flags)
        }
    }
}

/** Same digest as `ExtensionLoader.getSignatures`, taking the last (newest) certificate. */
fun signatureSha256(packageInfo: PackageInfo): String? {
    val signatures = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        val signingInfo = packageInfo.signingInfo ?: return null
        if (signingInfo.hasMultipleSigners()) {
            signingInfo.apkContentsSigners
        } else {
            signingInfo.signingCertificateHistory
        }
    } else {
        @Suppress("DEPRECATION")
        packageInfo.signatures
    }
    return signatures?.lastOrNull()?.let { Hash.sha256(it.toByteArray()) }
}

/** Unknown names are ignored, so a newer plugin keeps working on an older host. */
internal fun parseCapabilities(raw: String?): Set<Capability> =
    raw.splitList().mapNotNull(Capability::fromWire).toSet()

/** Missing or entirely unknown values fall back to manga and webtoon. */
internal fun parseContentTypes(raw: String?): Set<ContentType> =
    raw.splitList().mapNotNull(ContentType::fromWire).toSet()
        .ifEmpty { setOf(ContentType.MANGA, ContentType.WEBTOON) }

/** Missing or entirely unknown values fall back to android. */
internal fun parsePlatforms(raw: String?): Set<PluginPlatform> =
    raw.splitList().mapNotNull(PluginPlatform::fromWire).toSet()
        .ifEmpty { setOf(PluginPlatform.ANDROID) }

private fun String?.splitList(): List<String> =
    this?.split(',')?.map { it.trim() }?.filter { it.isNotEmpty() }.orEmpty()
