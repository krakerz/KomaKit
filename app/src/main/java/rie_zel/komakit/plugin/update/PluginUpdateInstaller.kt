package rie_zel.komakit.plugin.update

import android.app.Application
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.pm.PackageInfoCompat
import eu.kanade.tachiyomi.data.notification.NotificationHandler
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.ProgressListener
import eu.kanade.tachiyomi.util.storage.getUriCompat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import logcat.LogPriority
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.host.external.signatureSha256
import tachiyomi.core.common.util.system.logcat
import java.io.File

/** Why a plugin update could not be installed. */
sealed interface PluginUpdateFailure {
    /** The download failed or the file isn't a readable APK. */
    data class Download(val message: String) : PluginUpdateFailure

    /** The file is a different package, not newer, or signed with another key. */
    data object Rejected : PluginUpdateFailure

    data object SignatureMismatch : PluginUpdateFailure
}

sealed interface PluginUpdateResult {
    /** The system installer was opened; the user confirms there. */
    data object InstallPrompted : PluginUpdateResult

    data class Failed(val failure: PluginUpdateFailure) : PluginUpdateResult
}

/**
 * Downloads a plugin update, checks it is the same package, newer and signed with the key of the
 * installed plugin, then hands it to the system installer. Doesn't use the app-update download job:
 * its unique work would cancel an app update.
 */
class PluginUpdateInstaller(
    private val context: Application,
    private val network: NetworkHelper,
) {

    suspend fun install(
        update: PluginUpdate,
        installed: PluginOrigin,
        onProgress: (Float) -> Unit,
    ): PluginUpdateResult = withContext(Dispatchers.IO) {
        val dir = File(context.externalCacheDir ?: context.cacheDir, "plugin-updates").apply { mkdirs() }
        val file = File(dir, "${update.packageName}.apk")
        // The downloader resumes from the file's length, so a leftover would corrupt the new download.
        file.delete()
        try {
            network.downloadFileWithResume(
                update.downloadUrl,
                file,
                object : ProgressListener {
                    override fun update(bytesRead: Long, contentLength: Long, done: Boolean) {
                        if (contentLength > 0) onProgress((bytesRead.toFloat() / contentLength).coerceIn(0f, 1f))
                    }
                },
            )
        } catch (e: CancellationException) {
            file.delete()
            throw e
        } catch (e: Exception) {
            logcat(LogPriority.WARN, e) { "Plugin update download failed: ${update.packageName}" }
            file.delete()
            return@withContext PluginUpdateResult.Failed(PluginUpdateFailure.Download(e.message.orEmpty()))
        }

        val info = archiveInfo(file)
        val failure = if (info == null) {
            PluginUpdateFailure.Download("Not a valid APK")
        } else {
            verifyUpdate(
                packageName = info.packageName,
                versionCode = PackageInfoCompat.getLongVersionCode(info),
                signatureSha256 = signatureSha256(info),
                update = update,
                installed = installed,
                selfSignatureSha256 = if (installed is PluginOrigin.Bundled) selfSignatureSha256() else null,
            )
        }
        if (failure != null) {
            file.delete()
            return@withContext PluginUpdateResult.Failed(failure)
        }

        NotificationHandler.installApkPendingActivity(context, file.getUriCompat(context)).send()
        PluginUpdateResult.InstallPrompted
    }

    private fun archiveInfo(file: File): PackageInfo? {
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            @Suppress("DEPRECATION")
            PackageManager.GET_SIGNATURES
        }
        val pm = context.packageManager
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageArchiveInfo(file.absolutePath, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageArchiveInfo(file.absolutePath, flags)
        }
    }

    private fun selfSignatureSha256(): String? {
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            @Suppress("DEPRECATION")
            PackageManager.GET_SIGNATURES
        }
        val pm = context.packageManager
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageInfo(context.packageName, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(context.packageName, flags)
        }
        return signatureSha256(info)
    }
}

/** Null when the downloaded APK may replace [installed]: same package, newer, same signing key. */
fun verifyUpdate(
    packageName: String?,
    versionCode: Long,
    signatureSha256: String?,
    update: PluginUpdate,
    installed: PluginOrigin,
    selfSignatureSha256: String? = null,
): PluginUpdateFailure? {
    val (expectedPackage, minVersionCode, expectedSignature) = when (installed) {
        is PluginOrigin.External -> Triple(installed.packageName, installed.versionCode, installed.signatureSha256)
        PluginOrigin.Bundled -> Triple(update.packageName, 0L, selfSignatureSha256)
    }
    return when {
        packageName != update.packageName || packageName != expectedPackage -> PluginUpdateFailure.Rejected
        versionCode <= minVersionCode -> PluginUpdateFailure.Rejected
        signatureSha256 == null || !signatureSha256.equals(expectedSignature, ignoreCase = true) ->
            PluginUpdateFailure.SignatureMismatch
        else -> null
    }
}
