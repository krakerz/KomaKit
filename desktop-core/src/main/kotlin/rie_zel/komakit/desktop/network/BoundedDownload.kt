package rie_zel.komakit.desktop.network

import okhttp3.ResponseBody
import rie_zel.komakit.desktop.moveOver
import java.io.File

/**
 * Streams this body into [target] through a sibling temp file, so [target] is never left partial.
 * [maxBytes] holds even when Content-Length is missing or wrong.
 */
internal fun ResponseBody.saveTo(target: File, maxBytes: Long) {
    fun tooLarge(): Nothing {
        val limit = if (maxBytes >= MIB) "${maxBytes / MIB} MB" else "$maxBytes bytes"
        error("Download exceeds the $limit limit")
    }
    if (contentLength() > maxBytes) tooLarge()

    val tmp = File.createTempFile("dl-", ".part", target.absoluteFile.parentFile)
    try {
        byteStream().use { input ->
            tmp.outputStream().use { out ->
                val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                var total = 0L
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > maxBytes) tooLarge()
                    out.write(buffer, 0, read)
                }
            }
        }
        tmp.moveOver(target)
    } finally {
        tmp.delete()
    }
}

private const val MIB = 1024L * 1024
