@file:Suppress("unused")

package android.text

import android.graphics.Paint

open class TextPaint : Paint {
    @JvmField var bgColor: Int = 0

    @JvmField var baselineShift: Int = 0

    @JvmField var linkColor: Int = 0

    @JvmField var density: Float = 1f

    constructor() : super()

    constructor(flags: Int) : super(flags)

    constructor(p: Paint) : super(p)

    fun set(tp: TextPaint) {
        super.set(tp)
        bgColor = tp.bgColor
        baselineShift = tp.baselineShift
        linkColor = tp.linkColor
        density = tp.density
    }
}
