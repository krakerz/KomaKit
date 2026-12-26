@file:Suppress("unused")

package ca.mpreg.imagedecoder

import android.graphics.BitmapFactory
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import tachiyomi.decoder.ImageDecoder as TachiyomiImageDecoder

class ImageDecoder private constructor(
    private val bytes: ByteArray,
) : Closeable {
    private var decoded = false

    fun decodeNext(): Frame? {
        if (decoded) return null
        decoded = true

        val format = TachiyomiImageDecoder.findType(bytes)?.format
        if (format == TachiyomiImageDecoder.Format.Heif ||
            format == TachiyomiImageDecoder.Format.Avif ||
            format == TachiyomiImageDecoder.Format.Jxl
        ) {
            throw IOException("Unsupported image format: ${format.name}")
        }

        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            ?: throw IOException("Unsupported or unreadable image format: ${format?.name ?: "unknown"}")
        val buffer = ByteBuffer.allocateDirect(bitmap.byteCount)
        bitmap.copyPixelsToBuffer(buffer)
        buffer.flip()
        return Frame(bitmap.width, bitmap.height, buffer)
    }

    fun isHdr(): Boolean = false

    override fun close() {
        decoded = true
    }

    class Frame(
        val width: Int,
        val height: Int,
        val image: ByteBuffer,
    ) : Closeable {
        override fun close() {}
    }

    companion object {
        @JvmStatic
        fun open(stream: InputStream, cropBorders: Boolean = false): ImageDecoder =
            ImageDecoder(stream.readBytes())
    }
}
