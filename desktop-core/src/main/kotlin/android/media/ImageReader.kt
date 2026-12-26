@file:Suppress("unused")

package android.media

import android.os.Handler
import android.view.Surface
import rie_zel.komakit.desktop.compat.compatUnsupported

open class ImageReader private constructor() : AutoCloseable {
    open fun acquireLatestImage(): Image? = compatUnsupported("ImageReader", "acquireLatestImage")

    override fun close(): Unit = compatUnsupported("ImageReader", "close")

    open fun getSurface(): Surface = compatUnsupported("ImageReader", "getSurface")

    open fun setOnImageAvailableListener(listener: OnImageAvailableListener?, handler: Handler?): Unit =
        compatUnsupported("ImageReader", "setOnImageAvailableListener")

    fun interface OnImageAvailableListener {
        fun onImageAvailable(reader: ImageReader)
    }

    companion object {
        @JvmStatic
        fun newInstance(width: Int, height: Int, format: Int, maxImages: Int): ImageReader =
            compatUnsupported("ImageReader", "newInstance")
    }
}
