package eu.kanade.tachiyomi.ui.reader.plugin

import android.graphics.BitmapFactory
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import rie_zel.komakit.plugin.api.model.PageImage
import tachiyomi.core.common.util.system.ImageUtil
import java.io.InputStream

/** A reader page's bytes (the loader's own cached file or archive entry) handed to a plugin. */
class ReaderPageImage(private val streamFn: () -> InputStream) : PageImage {

    override val mimeType: String? by lazy { ImageUtil.findImageType(streamFn)?.mime }

    override fun open(): InputStream = streamFn()
}

fun ReaderPage.toPageImage(): PageImage? = stream?.let(::ReaderPageImage)

/** Decoded size of the image, or 0 x 0 when it can't be read. Blocking: call on an IO dispatcher. */
fun readBounds(streamFn: () -> InputStream): Pair<Int, Int> = try {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    streamFn().use { BitmapFactory.decodeStream(it, null, options) }
    maxOf(options.outWidth, 0) to maxOf(options.outHeight, 0)
} catch (_: Exception) {
    0 to 0
}
