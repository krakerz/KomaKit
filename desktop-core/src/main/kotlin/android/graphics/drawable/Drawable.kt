@file:Suppress("unused")

package android.graphics.drawable

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.PixelFormat
import android.graphics.Rect

abstract class Drawable {
    private val boundsRect = Rect()

    abstract fun draw(canvas: Canvas)
    abstract fun setAlpha(alpha: Int)
    abstract fun setColorFilter(colorFilter: ColorFilter?)
    abstract fun getOpacity(): Int

    fun getBounds(): Rect = boundsRect
    fun copyBounds(): Rect = Rect(boundsRect)
    open fun setBounds(left: Int, top: Int, right: Int, bottom: Int) = boundsRect.set(left, top, right, bottom)
    open fun setBounds(bounds: Rect) = setBounds(bounds.left, bounds.top, bounds.right, bounds.bottom)
    open fun getIntrinsicWidth(): Int = -1
    open fun getIntrinsicHeight(): Int = -1

    /** Nothing is on screen, so there is nothing to redraw. */
    open fun invalidateSelf() = Unit
}

open class ColorDrawable() : Drawable() {
    private var argb = 0

    constructor(color: Int) : this() {
        argb = color
    }

    fun getColor(): Int = argb
    fun setColor(color: Int) {
        argb = color
    }

    override fun draw(canvas: Canvas) {
        canvas.save()
        canvas.clipRect(getBounds())
        canvas.drawColor(argb)
        canvas.restore()
    }

    override fun setAlpha(alpha: Int) {
        argb = (argb and 0x00FFFFFF) or ((alpha and 0xFF) shl 24)
    }

    override fun setColorFilter(colorFilter: ColorFilter?) = Unit

    override fun getOpacity(): Int = when (argb ushr 24) {
        255 -> PixelFormat.OPAQUE
        0 -> PixelFormat.TRANSPARENT
        else -> PixelFormat.TRANSLUCENT
    }
}
