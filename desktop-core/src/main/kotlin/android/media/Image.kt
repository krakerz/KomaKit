@file:Suppress("unused")

package android.media

import java.nio.ByteBuffer

abstract class Image : AutoCloseable {
    abstract override fun close()
    abstract fun getWidth(): Int
    abstract fun getHeight(): Int
    abstract fun getPlanes(): Array<Plane>

    abstract class Plane {
        abstract fun getBuffer(): ByteBuffer
        abstract fun getPixelStride(): Int
        abstract fun getRowStride(): Int
    }
}
