@file:Suppress("unused")

package tachiyomi.decoder

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Rect
import java.io.IOException
import java.io.InputStream

class ImageDecoder private constructor(
    private val bytes: ByteArray,
    val width: Int,
    val height: Int,
    private val format: Format?,
) {
    var isRecycled: Boolean = false
        private set

    fun decode(region: Rect = Rect(0, 0, width, height), sampleSize: Int = 1): Bitmap? {
        if (isRecycled) return null
        if (format != null && format in UNSUPPORTED_FORMATS) {
            throw IOException("Unsupported image format: ${format.name}")
        }

        val sample = sampleSize.coerceAtLeast(1)
        val fullRegion = region.left <= 0 && region.top <= 0 && region.right >= width && region.bottom >= height
        // BitmapFactory only samples by powers of two.
        if (fullRegion && sample.countOneBits() == 1) {
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
                ?: throw IOException("Unsupported or unreadable image format: ${format?.name ?: "unknown"}")
        }

        val full = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            ?: throw IOException("Unsupported or unreadable image format: ${format?.name ?: "unknown"}")
        val cropped = if (fullRegion) {
            full
        } else {
            val left = region.left.coerceIn(0, full.width - 1)
            val top = region.top.coerceIn(0, full.height - 1)
            val right = region.right.coerceIn(left + 1, full.width)
            val bottom = region.bottom.coerceIn(top + 1, full.height)
            Bitmap.createBitmap(full, left, top, right - left, bottom - top)
        }
        if (sample <= 1) return cropped
        val dstW = (cropped.width / sample).coerceAtLeast(1)
        val dstH = (cropped.height / sample).coerceAtLeast(1)
        return Bitmap.createScaledBitmap(cropped, dstW, dstH, true)
    }

    fun recycle() {
        isRecycled = true
    }

    enum class Format {
        Jpeg,
        Png,
        Webp,
        Gif,
        Heif,
        Avif,
        Jxl,
        ;

        companion object {
            @JvmStatic
            fun from(value: Int): Format = entries.getOrNull(value)
                ?: throw IllegalArgumentException("Unknown image format ordinal: $value")
        }
    }

    data class ImageType(val format: Format, val isAnimated: Boolean) {
        constructor(formatOrdinal: Int, isAnimated: Boolean) : this(Format.from(formatOrdinal), isAnimated)
    }

    companion object {
        private val UNSUPPORTED_FORMATS = setOf(Format.Heif, Format.Avif, Format.Jxl)

        @JvmStatic
        fun newInstance(
            stream: InputStream,
            cropBorders: Boolean = false,
            displayProfile: ByteArray? = null,
        ): ImageDecoder? {
            val bytes = stream.readBytes()
            if (bytes.isEmpty()) return null
            val type = findType(bytes)
            if (type?.format != null && type.format in UNSUPPORTED_FORMATS) {
                throw IOException("Unsupported image format: ${type.format.name}")
            }
            val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
            if (opts.outWidth <= 0 || opts.outHeight <= 0) return null
            return ImageDecoder(bytes, opts.outWidth, opts.outHeight, type?.format)
        }

        @JvmStatic
        fun findType(bytes: ByteArray): ImageType? {
            if (bytes.size < 2) return null

            // JPEG: FF D8 FF
            if (bytes.size >= 3 &&
                bytes[0] == 0xFF.toByte() &&
                bytes[1] == 0xD8.toByte() &&
                bytes[2] == 0xFF.toByte()
            ) {
                return ImageType(Format.Jpeg, false)
            }

            // PNG: 89 50 4E 47 0D 0A 1A 0A
            if (bytes.size >= 8 &&
                bytes[0] == 0x89.toByte() &&
                bytes[1] == 0x50.toByte() &&
                bytes[2] == 0x4E.toByte() &&
                bytes[3] == 0x47.toByte() &&
                bytes[4] == 0x0D.toByte() &&
                bytes[5] == 0x0A.toByte() &&
                bytes[6] == 0x1A.toByte() &&
                bytes[7] == 0x0A.toByte()
            ) {
                return ImageType(Format.Png, hasPngActl(bytes))
            }

            // GIF: GIF87a / GIF89a
            if (bytes.size >= 6 &&
                bytes[0] == 'G'.code.toByte() &&
                bytes[1] == 'I'.code.toByte() &&
                bytes[2] == 'F'.code.toByte() &&
                bytes[3] == '8'.code.toByte() &&
                (bytes[4] == '7'.code.toByte() || bytes[4] == '9'.code.toByte()) &&
                bytes[5] == 'a'.code.toByte()
            ) {
                return ImageType(Format.Gif, true)
            }

            // WebP: RIFF....WEBP
            if (bytes.size >= 12 &&
                bytes[0] == 'R'.code.toByte() &&
                bytes[1] == 'I'.code.toByte() &&
                bytes[2] == 'F'.code.toByte() &&
                bytes[3] == 'F'.code.toByte() &&
                bytes[8] == 'W'.code.toByte() &&
                bytes[9] == 'E'.code.toByte() &&
                bytes[10] == 'B'.code.toByte() &&
                bytes[11] == 'P'.code.toByte()
            ) {
                val animated = bytes.size >= 21 &&
                    bytes[12] == 'V'.code.toByte() &&
                    bytes[13] == 'P'.code.toByte() &&
                    bytes[14] == '8'.code.toByte() &&
                    bytes[15] == 'X'.code.toByte() &&
                    (bytes[20].toInt() and 0x02) != 0
                return ImageType(Format.Webp, animated)
            }

            // JXL: FF 0A or container box 00 00 00 0C 4A 58 4C 20 0D 0A 87 0A
            if ((bytes[0] == 0xFF.toByte() && bytes[1] == 0x0A.toByte()) ||
                (
                    bytes.size >= 12 &&
                        bytes[0] == 0x00.toByte() &&
                        bytes[1] == 0x00.toByte() &&
                        bytes[2] == 0x00.toByte() &&
                        bytes[3] == 0x0C.toByte() &&
                        bytes[4] == 0x4A.toByte() &&
                        bytes[5] == 0x58.toByte() &&
                        bytes[6] == 0x4C.toByte() &&
                        bytes[7] == 0x20.toByte() &&
                        bytes[8] == 0x0D.toByte() &&
                        bytes[9] == 0x0A.toByte() &&
                        bytes[10] == 0x87.toByte() &&
                        bytes[11] == 0x0A.toByte()
                    )
            ) {
                return ImageType(Format.Jxl, false)
            }

            // ISO BMFF (AVIF / HEIF): ....ftyp<brand>
            if (bytes.size >= 12 &&
                bytes[4] == 'f'.code.toByte() &&
                bytes[5] == 't'.code.toByte() &&
                bytes[6] == 'y'.code.toByte() &&
                bytes[7] == 'p'.code.toByte()
            ) {
                val brand = String(bytes, 8, 4, Charsets.US_ASCII)
                return when (brand) {
                    "avif", "avio" -> ImageType(Format.Avif, false)
                    "avis" -> ImageType(Format.Avif, true)
                    "heic", "heix", "heif", "mif1" -> ImageType(Format.Heif, false)
                    "hevc", "hevx", "heis", "msf1" -> ImageType(Format.Heif, true)
                    else -> null
                }
            }

            return null
        }

        private fun hasPngActl(bytes: ByteArray): Boolean {
            var pos = 8
            while (pos + 8 <= bytes.size) {
                val len = ((bytes[pos].toInt() and 0xFF) shl 24) or
                    ((bytes[pos + 1].toInt() and 0xFF) shl 16) or
                    ((bytes[pos + 2].toInt() and 0xFF) shl 8) or
                    (bytes[pos + 3].toInt() and 0xFF)
                val type = String(bytes, pos + 4, 4, Charsets.US_ASCII)
                if (type == "acTL") return true
                if (type == "IDAT" || type == "IEND") return false
                if (len < 0 || len > bytes.size - pos - 12) return false
                pos += 12 + len
            }
            return false
        }
    }
}
