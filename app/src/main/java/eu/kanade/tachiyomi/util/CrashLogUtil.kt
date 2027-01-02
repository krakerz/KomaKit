package eu.kanade.tachiyomi.util

import android.content.Context
import android.os.Build
import android.os.Process
import eu.kanade.domain.base.BasePreferences
import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.extension.ExtensionManager
import eu.kanade.tachiyomi.util.storage.getUriCompat
import eu.kanade.tachiyomi.util.system.WebViewUtil
import eu.kanade.tachiyomi.util.system.toShareIntent
import eu.kanade.tachiyomi.util.system.toast
import exh.log.EHLogLevel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import logcat.LogPriority
import rie_zel.komakit.plugin.host.PluginHost
import rie_zel.komakit.plugin.host.PluginOrigin
import tachiyomi.core.common.util.lang.withUIContext
import tachiyomi.core.common.util.system.logcat
import tachiyomi.domain.storage.service.StorageManager
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.File
import java.io.InputStream
import java.time.LocalDateTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class CrashLogUtil(
    private val context: Context,
    private val extensionManager: ExtensionManager = Injekt.get(),
    private val preferences: BasePreferences = Injekt.get(),
    private val pluginHost: PluginHost = Injekt.get(),
    private val storageManager: StorageManager = Injekt.get(),
) {

    suspend fun dumpLogs(exception: Throwable? = null) = withContext(Dispatchers.IO + NonCancellable) {
        try {
            val cacheDir = (context.externalCacheDir ?: context.cacheDir).apply { mkdirs() }
            cleanupOldLogFiles(cacheDir)

            val timestamp = LocalDateTime.now().format(EXPORT_TIMESTAMP_FORMAT)
            val zipFile = File(cacheDir, "komakit-logs-$timestamp.zip")
            val sanitizer = LogSanitizer()

            val entries = linkedMapOf<String, String>()
            entries["device-info.txt"] = sanitizer.sanitize(getAnonymizedDebugInfo())
            entries["extensions-and-plugins.txt"] = sanitizer.sanitize(getExtensionsAndPluginsInfo())
            exception?.let {
                entries["crash.txt"] = sanitizer.sanitize(it.stackTraceToString())
            }
            entries["logcat.txt"] = sanitizer.sanitize(captureLogcat())
            collectAppLogs(sanitizer).forEach { (name, content) ->
                entries["app-logs/$name"] = content
            }

            DiagnosticLogBundler.writeDiagnosticZip(zipFile, entries)

            val uri = zipFile.getUriCompat(context)
            withUIContext {
                context.startActivity(uri.toShareIntent(context, "application/zip"))
            }
        } catch (e: Throwable) {
            logcat(LogPriority.WARN, e) { "Failed to export diagnostic logs" }
            withUIContext { context.toast("Failed to get logs") }
        }
    }

    fun getDebugInfo(): String {
        return """
            App ID: ${BuildConfig.APPLICATION_ID}
            App version: ${BuildConfig.VERSION_NAME} (${BuildConfig.COMMIT_SHA}, ${BuildConfig.VERSION_CODE}, ${BuildConfig.BUILD_TIME})
            Build version: ${BuildConfig.COMMIT_COUNT}
            Installation ID: ${preferences.installationId.get()}
            Android version: ${Build.VERSION.RELEASE} (SDK ${Build.VERSION.SDK_INT}; build ${Build.DISPLAY})
            Device brand: ${Build.BRAND}
            Device manufacturer: ${Build.MANUFACTURER}
            Device name: ${Build.DEVICE} (${Build.PRODUCT})
            Device model: ${Build.MODEL}
            WebView: ${WebViewUtil.getVersion(context)}
            Current time: ${OffsetDateTime.now(ZoneId.systemDefault())}
        """.trimIndent()
    }

    fun getAnonymizedDebugInfo(): String {
        val runtime = Runtime.getRuntime()
        val usedMb = (runtime.totalMemory() - runtime.freeMemory()) / (1024 * 1024)
        val maxMb = runtime.maxMemory() / (1024 * 1024)

        return """
            App ID: ${BuildConfig.APPLICATION_ID}
            App version: ${BuildConfig.VERSION_NAME} (${BuildConfig.COMMIT_SHA}, ${BuildConfig.VERSION_CODE}, ${BuildConfig.BUILD_TIME})
            Build type: ${BuildConfig.BUILD_TYPE}
            Build version: ${BuildConfig.COMMIT_COUNT}
            Android version: ${Build.VERSION.RELEASE} (SDK ${Build.VERSION.SDK_INT}; build ${Build.DISPLAY})
            Device brand: ${Build.BRAND}
            Device manufacturer: ${Build.MANUFACTURER}
            Device name: ${Build.DEVICE} (${Build.PRODUCT})
            Device model: ${Build.MODEL}
            WebView: ${WebViewUtil.getVersion(context)}
            Log level: ${EHLogLevel.currentLogLevel.name}
            JVM heap: $usedMb / $maxMb MB
            Current time: ${OffsetDateTime.now(ZoneId.systemDefault())}
        """.trimIndent()
    }

    private fun getExtensionsAndPluginsInfo(): String {
        val availableExtensions = extensionManager.availableExtensionsFlow.value.associateBy { it.pkgName }
        val extensionItems = extensionManager.installedExtensionsFlow.value.map { ext ->
            val available = availableExtensions[ext.pkgName]
            val hasUpdate = (available?.versionCode ?: 0) > ext.versionCode
            DiagnosticLogBundler.InstalledExtensionReportItem(
                name = ext.name,
                pkgName = ext.pkgName,
                versionName = ext.versionName,
                versionCode = ext.versionCode,
                availableVersionName = if (hasUpdate) available?.versionName ?: "?" else null,
                isObsolete = ext.isObsolete,
            )
        }

        val pluginItems = runCatching {
            pluginHost.entries.value.map { entry ->
                val origin = when (val o = entry.origin) {
                    is PluginOrigin.Bundled -> "Bundled"
                    is PluginOrigin.External -> "External(${o.packageName}, versionCode=${o.versionCode})"
                }
                DiagnosticLogBundler.PluginReportItem(
                    id = entry.id,
                    name = entry.descriptor.name,
                    origin = origin,
                    enabled = entry.enabled,
                    trust = entry.trust.name,
                    status = entry.status.toString(),
                    capabilities = entry.descriptor.capabilities.map { it.name }.sorted(),
                )
            }
        }.getOrElse { emptyList() }

        return DiagnosticLogBundler.formatExtensionsAndPluginsReport(extensionItems, pluginItems)
    }

    private fun captureLogcat(): String {
        val pidOutput = runLogcat(listOf("logcat", "-d", "-v", "threadtime", "--pid=${Process.myPid()}"))
        if (pidOutput.isNotBlank()) return pidOutput
        return runLogcat(listOf("logcat", "*:W", "-d", "-v", "threadtime"))
    }

    private fun runLogcat(command: List<String>): String {
        return try {
            val process = ProcessBuilder(command)
                .redirectErrorStream(true)
                .start()

            var output = ""
            val readerThread = thread(start = true, name = "logcat-reader") {
                output = runCatching {
                    DiagnosticLogBundler.tailUtf8(process.inputStream, DiagnosticLogBundler.MAX_LOGCAT_BYTES)
                }.getOrDefault("")
            }

            val finished = process.waitFor(DiagnosticLogBundler.LOGCAT_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            if (!finished) {
                process.destroyForcibly()
            }
            readerThread.join(1_000L)
            output
        } catch (e: Throwable) {
            logcat(LogPriority.WARN, e) { "Failed to capture logcat" }
            ""
        }
    }

    private fun collectAppLogs(sanitizer: LogSanitizer): Map<String, String> {
        val result = linkedMapOf<String, String>()
        try {
            val logsDir = storageManager.getLogsDirectory() ?: return result
            val files = logsDir.listFiles().orEmpty()
                .filter { it.isFile && it.name?.endsWith(".txt", ignoreCase = true) == true }
                .sortedWith(compareByDescending<com.hippo.unifile.UniFile> { it.lastModified() }.thenByDescending { it.name.orEmpty() })
                .take(DiagnosticLogBundler.MAX_APP_LOG_FILES)

            files.forEach { uniFile ->
                val rawName = uniFile.name ?: return@forEach
                val safeName = rawName.replace(Regex("""[^\w.-]"""), "_")
                val content = runCatching {
                    uniFile.openInputStream().use { stream: InputStream ->
                        DiagnosticLogBundler.tailUtf8(stream, DiagnosticLogBundler.MAX_APP_LOG_FILE_BYTES)
                    }
                }.getOrElse { e ->
                    logcat(LogPriority.WARN, e) { "Failed to read app log $rawName" }
                    return@forEach
                }
                result[safeName] = sanitizer.sanitize(content)
            }
        } catch (e: Throwable) {
            logcat(LogPriority.WARN, e) { "Failed to access app logs directory" }
        }
        return result
    }

    private fun cleanupOldLogFiles(cacheDir: File) {
        cacheDir.listFiles().orEmpty()
            .filter { file ->
                file.isFile && (
                    file.name == LEGACY_LOG_FILE ||
                        (file.name.startsWith("komakit-logs-") && file.name.endsWith(".zip"))
                    )
            }
            .forEach { file ->
                runCatching { file.delete() }
            }
    }

    companion object {
        private const val LEGACY_LOG_FILE = "komakit_crash_logs.txt"
        private val EXPORT_TIMESTAMP_FORMAT = DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss")
    }
}
