@file:Suppress("unused")

package android.text.style

import android.graphics.Typeface
import android.text.TextPaint

interface UpdateAppearance

interface UpdateLayout : UpdateAppearance

abstract class CharacterStyle {
    abstract fun updateDrawState(tp: TextPaint)

    open fun getUnderlying(): CharacterStyle = this
}

abstract class MetricAffectingSpan :
    CharacterStyle(),
    UpdateLayout {
    abstract fun updateMeasureState(textPaint: TextPaint)
}

/** A metric span whose measure and draw changes are the same. */
abstract class SameMetricSpan internal constructor() : MetricAffectingSpan() {
    override fun updateDrawState(tp: TextPaint) = apply(tp)

    override fun updateMeasureState(textPaint: TextPaint) = apply(textPaint)

    internal abstract fun apply(paint: TextPaint)
}

open class StyleSpan(private val style: Int) : SameMetricSpan() {
    fun getStyle(): Int = style

    override fun apply(paint: TextPaint) {
        val old = paint.getTypeface() ?: Typeface.DEFAULT
        paint.setTypeface(Typeface.create(old, old.style or style))
    }
}

open class TypefaceSpan private constructor(private val family: String?, private val face: Typeface?) :
    SameMetricSpan() {
    constructor(family: String?) : this(family, null)

    constructor(typeface: Typeface) : this(null, typeface)

    fun getFamily(): String? = family

    fun getTypeface(): Typeface? = face

    override fun apply(paint: TextPaint) {
        if (face != null) {
            paint.setTypeface(face)
        } else if (family != null) {
            paint.setTypeface(Typeface.create(family, paint.getTypeface()?.style ?: Typeface.NORMAL))
        }
    }
}

open class RelativeSizeSpan(private val proportion: Float) : SameMetricSpan() {
    fun getSizeChange(): Float = proportion

    override fun apply(paint: TextPaint) {
        paint.textSize *= proportion
    }
}

open class AbsoluteSizeSpan @JvmOverloads constructor(private val size: Int, private val dip: Boolean = false) :
    SameMetricSpan() {
    fun getSize(): Int = size

    fun getDip(): Boolean = dip

    override fun apply(paint: TextPaint) {
        paint.textSize = if (dip) size * paint.density else size.toFloat()
    }
}

open class SuperscriptSpan : SameMetricSpan() {
    override fun apply(paint: TextPaint) {
        paint.baselineShift += (paint.ascent() / 2).toInt()
    }
}

open class SubscriptSpan : SameMetricSpan() {
    override fun apply(paint: TextPaint) {
        paint.baselineShift -= (paint.ascent() / 2).toInt()
    }
}

open class ForegroundColorSpan(private val color: Int) :
    CharacterStyle(),
    UpdateAppearance {
    fun getForegroundColor(): Int = color

    override fun updateDrawState(tp: TextPaint) {
        tp.color = color
    }
}

open class BackgroundColorSpan(private val color: Int) :
    CharacterStyle(),
    UpdateAppearance {
    fun getBackgroundColor(): Int = color

    override fun updateDrawState(tp: TextPaint) {
        tp.bgColor = color
    }
}

open class UnderlineSpan :
    CharacterStyle(),
    UpdateAppearance {
    override fun updateDrawState(tp: TextPaint) {
        tp.isUnderlineText = true
    }
}

open class StrikethroughSpan :
    CharacterStyle(),
    UpdateAppearance {
    override fun updateDrawState(tp: TextPaint) {
        tp.isStrikeThruText = true
    }
}

abstract class ClickableSpan :
    CharacterStyle(),
    UpdateAppearance {
    override fun updateDrawState(tp: TextPaint) {
        // A plain TextPaint has no link color; keep the text visible then.
        if (tp.linkColor != 0) tp.color = tp.linkColor
        tp.isUnderlineText = true
    }
}

open class URLSpan(private val url: String) : ClickableSpan() {
    fun getURL(): String = url
}
