@file:Suppress("unused")

package android.media

import android.graphics.Bitmap
import rie_zel.komakit.desktop.compat.compatUnsupported

open class MediaMetadataRetriever {
    init {
        compatUnsupported("MediaMetadataRetriever", "<init>")
    }

    open fun release(): Unit = compatUnsupported("MediaMetadataRetriever", "release")

    open fun extractMetadata(keyCode: Int): String? = compatUnsupported("MediaMetadataRetriever", "extractMetadata")

    open fun getFramesAtIndex(frameIndex: Int, numFrames: Int): List<Bitmap> =
        compatUnsupported("MediaMetadataRetriever", "getFramesAtIndex")

    open fun setDataSource(dataSource: MediaDataSource): Unit =
        compatUnsupported("MediaMetadataRetriever", "setDataSource")
}
