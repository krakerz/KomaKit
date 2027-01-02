package eu.kanade.tachiyomi.util

import java.io.File
import java.io.InputStream
import java.nio.charset.StandardCharsets
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

object DiagnosticLogBundler {
    const val MAX_LOGCAT_BYTES = 512 * 1024
    const val MAX_APP_LOG_FILES = 3
    const val MAX_APP_LOG_FILE_BYTES = 512 * 1024
    const val LOGCAT_TIMEOUT_SECONDS = 5L

    data class InstalledExtensionReportItem(
        val name: String,
        val pkgName: String,
        val versionName: String,
        val versionCode: Long,
        val availableVersionName: String? = null,
        val isObsolete: Boolean = false,
    )

    data class PluginReportItem(
        val id: String,
        val name: String,
        val origin: String,
        val enabled: Boolean,
        val trust: String,
        val status: String,
        val capabilities: List<String>,
    )

    /**
     * Reads at most the last [maxBytes] bytes from [inputStream], keeping UTF-8 boundaries intact
     * and prefixing a truncation notice when bytes were dropped.
     */
    fun tailUtf8(inputStream: InputStream, maxBytes: Int): String {
        if (maxBytes <= 0) return ""

        val ring = ByteArray(maxBytes)
        val buffer = ByteArray(8192)
        var writePos = 0
        var totalRead = 0L

        while (true) {
            val read = inputStream.read(buffer)
            if (read <= 0) break

            if (read >= maxBytes) {
                System.arraycopy(buffer, read - maxBytes, ring, 0, maxBytes)
                writePos = 0
                totalRead += read
            } else {
                val firstPart = minOf(read, maxBytes - writePos)
                System.arraycopy(buffer, 0, ring, writePos, firstPart)
                val secondPart = read - firstPart
                if (secondPart > 0) {
                    System.arraycopy(buffer, firstPart, ring, 0, secondPart)
                }
                writePos = (writePos + read) % maxBytes
                totalRead += read
            }
        }

        if (totalRead == 0L) return ""

        val truncated = totalRead > maxBytes
        val ordered = if (!truncated) {
            ring.copyOf(totalRead.toInt())
        } else {
            ByteArray(maxBytes).also { out ->
                val tailLen = maxBytes - writePos
                System.arraycopy(ring, writePos, out, 0, tailLen)
                if (writePos > 0) {
                    System.arraycopy(ring, 0, out, tailLen, writePos)
                }
            }
        }

        // Skip leading UTF-8 continuation bytes (0b10xxxxxx) when truncated mid-character.
        var startIndex = 0
        if (truncated) {
            while (startIndex < ordered.size && (ordered[startIndex].toInt() and 0xC0) == 0x80) {
                startIndex++
            }
        }

        val text = String(ordered, startIndex, ordered.size - startIndex, StandardCharsets.UTF_8)
        return if (truncated) {
            val kb = maxOf(1, maxBytes / 1024)
            "[... truncated to last $kb KB ...]\n$text"
        } else {
            text
        }
    }

    /**
     * Writes [entries] into [outputFile] as a UTF-8 `.zip` archive in deterministic key order.
     */
    fun writeDiagnosticZip(outputFile: File, entries: Map<String, String>) {
        outputFile.parentFile?.mkdirs()
        ZipOutputStream(outputFile.outputStream().buffered()).use { zip ->
            entries.toSortedMap().forEach { (name, content) ->
                zip.putNextEntry(ZipEntry(name))
                zip.write(content.toByteArray(StandardCharsets.UTF_8))
                zip.closeEntry()
            }
        }
    }

    /**
     * Formats installed extensions and plugins without repo URLs, source preferences, or plugin settings.
     */
    fun formatExtensionsAndPluginsReport(
        extensions: List<InstalledExtensionReportItem>,
        plugins: List<PluginReportItem>,
    ): String {
        val sortedExtensions = extensions.sortedWith(compareBy({ it.name.lowercase() }, { it.pkgName }))
        val outdatedCount = sortedExtensions.count { it.availableVersionName != null }
        val obsoleteCount = sortedExtensions.count { it.isObsolete }

        val sb = StringBuilder()
        sb.appendLine("Extensions: ${sortedExtensions.size} installed, $outdatedCount outdated, $obsoleteCount obsolete")
        if (sortedExtensions.isEmpty()) {
            sb.appendLine("(none)")
        } else {
            sortedExtensions.forEach { ext ->
                sb.appendLine("- ${ext.name} (${ext.pkgName}) ${ext.versionName} (${ext.versionCode})")
                ext.availableVersionName?.let { available ->
                    sb.appendLine("  Available: $available")
                }
                if (ext.isObsolete) {
                    sb.appendLine("  Obsolete: true")
                }
            }
        }

        sb.appendLine()
        val sortedPlugins = plugins.sortedWith(compareBy({ it.name.lowercase() }, { it.id }))
        sb.appendLine("Plugins: ${sortedPlugins.size} installed")
        if (sortedPlugins.isEmpty()) {
            sb.appendLine("(none)")
        } else {
            sortedPlugins.forEach { plugin ->
                val caps = if (plugin.capabilities.isEmpty()) "none" else plugin.capabilities.joinToString(", ")
                sb.appendLine("- ${plugin.name} (${plugin.id})")
                sb.appendLine("  Origin: ${plugin.origin}")
                sb.appendLine("  Enabled: ${plugin.enabled}, Trust: ${plugin.trust}, Status: ${plugin.status}")
                sb.appendLine("  Capabilities: $caps")
            }
        }

        return sb.toString().trimEnd()
    }
}
