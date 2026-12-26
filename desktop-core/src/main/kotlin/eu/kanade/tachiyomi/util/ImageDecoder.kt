package eu.kanade.tachiyomi.util

import android.graphics.Bitmap
import java.io.IOException
import java.io.InputStream
import tachiyomi.decoder.ImageDecoder as TachiyomiImageDecoder

@Suppress("unused")
object ImageDecoder {
    fun decode(stream: InputStream): Bitmap {
        val decoder = TachiyomiImageDecoder.newInstance(stream)
            ?: throw IOException("Unsupported image")
        return try {
            decoder.decode() ?: throw IOException("Unsupported image")
        } finally {
            decoder.recycle()
        }
    }
}
