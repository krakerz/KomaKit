@file:Suppress("unused")

package android.graphics

import java.awt.AlphaComposite
import java.awt.BasicStroke
import java.awt.Composite
import java.awt.font.TextAttribute
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt

open class Paint @JvmOverloads constructor(flags: Int = 0) {
    enum class Style { FILL, STROKE, FILL_AND_STROKE }
    enum class Cap { BUTT, ROUND, SQUARE }
    enum class Join { MITER, ROUND, BEVEL }
    enum class Align { LEFT, CENTER, RIGHT }

    class FontMetrics {
        @JvmField var top: Float = 0f

        @JvmField var ascent: Float = 0f

        @JvmField var descent: Float = 0f

        @JvmField var bottom: Float = 0f

        @JvmField var leading: Float = 0f
    }

    class FontMetricsInt {
        @JvmField var top: Int = 0

        @JvmField var ascent: Int = 0

        @JvmField var descent: Int = 0

        @JvmField var bottom: Int = 0

        @JvmField var leading: Int = 0
    }

    var color: Int = Color.BLACK
    var alpha: Int
        get() = color ushr 24
        set(value) {
            color = (color and 0x00FFFFFF) or ((value and 0xFF) shl 24)
        }
    var style: Style = Style.FILL
    var strokeWidth: Float = 0f
    var strokeCap: Cap = Cap.BUTT
    var strokeJoin: Join = Join.MITER
    var strokeMiter: Float = 4f
    var isAntiAlias: Boolean = false
    var isFilterBitmap: Boolean = false
    var isDither: Boolean = false
    var isUnderlineText: Boolean = false
    var isStrikeThruText: Boolean = false
    var isFakeBoldText: Boolean = false
    var isLinearText: Boolean = false
    var isSubpixelText: Boolean = false
    var textSize: Float = 12f
    var textScaleX: Float = 1f
    var textSkewX: Float = 0f
    var letterSpacing: Float = 0f
    var textAlign: Align = Align.LEFT
    private var typefaceValue: Typeface? = null
    private var xfermodeValue: Xfermode? = null
    private var colorFilterValue: ColorFilter? = null

    var flags: Int
        get() = bit(isAntiAlias, ANTI_ALIAS_FLAG) or bit(isFilterBitmap, FILTER_BITMAP_FLAG) or
            bit(isDither, DITHER_FLAG) or bit(isUnderlineText, UNDERLINE_TEXT_FLAG) or
            bit(isStrikeThruText, STRIKE_THRU_TEXT_FLAG) or bit(isFakeBoldText, FAKE_BOLD_TEXT_FLAG) or
            bit(isLinearText, LINEAR_TEXT_FLAG) or bit(isSubpixelText, SUBPIXEL_TEXT_FLAG)
        set(value) {
            isAntiAlias = value and ANTI_ALIAS_FLAG != 0
            isFilterBitmap = value and FILTER_BITMAP_FLAG != 0
            isDither = value and DITHER_FLAG != 0
            isUnderlineText = value and UNDERLINE_TEXT_FLAG != 0
            isStrikeThruText = value and STRIKE_THRU_TEXT_FLAG != 0
            isFakeBoldText = value and FAKE_BOLD_TEXT_FLAG != 0
            isLinearText = value and LINEAR_TEXT_FLAG != 0
            isSubpixelText = value and SUBPIXEL_TEXT_FLAG != 0
        }

    init {
        this.flags = flags
    }

    constructor(src: Paint) : this(0) {
        set(src)
    }

    private fun bit(on: Boolean, flag: Int): Int = if (on) flag else 0

    fun set(src: Paint) {
        color = src.color
        style = src.style
        strokeWidth = src.strokeWidth
        strokeCap = src.strokeCap
        strokeJoin = src.strokeJoin
        strokeMiter = src.strokeMiter
        flags = src.flags
        textSize = src.textSize
        textScaleX = src.textScaleX
        textSkewX = src.textSkewX
        letterSpacing = src.letterSpacing
        textAlign = src.textAlign
        typefaceValue = src.typefaceValue
        xfermodeValue = src.xfermodeValue
        colorFilterValue = src.colorFilterValue
    }

    fun reset() = set(Paint())

    fun setARGB(a: Int, r: Int, g: Int, b: Int) {
        color = Color.argb(a, r, g, b)
    }

    fun getTypeface(): Typeface? = typefaceValue
    fun setTypeface(typeface: Typeface?): Typeface? = typeface.also { typefaceValue = it }
    fun getXfermode(): Xfermode? = xfermodeValue
    fun setXfermode(xfermode: Xfermode?): Xfermode? = xfermode.also { xfermodeValue = it }
    fun getColorFilter(): ColorFilter? = colorFilterValue
    fun setColorFilter(filter: ColorFilter?): ColorFilter? = filter.also { colorFilterValue = it }

    fun measureText(text: String): Float = TextShaping.advance(text, this)
    fun measureText(text: String, start: Int, end: Int): Float = measureText(text.substring(start, end))
    fun measureText(text: CharSequence, start: Int, end: Int): Float =
        measureText(text.subSequence(start, end).toString())
    fun measureText(text: CharArray, index: Int, count: Int): Float = measureText(String(text, index, count))

    fun getTextWidths(text: String, widths: FloatArray): Int {
        var i = 0
        while (i < text.length) {
            val n = Character.charCount(text.codePointAt(i))
            widths[i] = measureText(text, i, i + n)
            if (n == 2) widths[i + 1] = 0f
            i += n
        }
        return text.length
    }

    fun breakText(text: String, measureForwards: Boolean, maxWidth: Float, measuredWidth: FloatArray?): Int {
        var count = 0
        var width = 0f
        while (count < text.length) {
            val n = Character.charCount(
                if (measureForwards) text.codePointAt(count) else text.codePointBefore(text.length - count),
            )
            val next = if (measureForwards) {
                measureText(text, 0, count + n)
            } else {
                measureText(text, text.length - count - n, text.length)
            }
            if (next > maxWidth) break
            count += n
            width = next
        }
        measuredWidth?.let { if (it.isNotEmpty()) it[0] = width }
        return count
    }

    fun getTextBounds(text: String, start: Int, end: Int, bounds: Rect) {
        val box = TextShaping.layout(text.substring(start, end), this)?.bounds
        if (box == null || box.isEmpty) {
            bounds.setEmpty()
        } else {
            bounds.set(floor(box.minX).toInt(), floor(box.minY).toInt(), ceil(box.maxX).toInt(), ceil(box.maxY).toInt())
        }
    }

    fun getTextBounds(text: CharArray, index: Int, count: Int, bounds: Rect) =
        getTextBounds(String(text, index, count), 0, count, bounds)

    fun getFontMetrics(metrics: FontMetrics?): Float {
        val line = TextShaping.lineMetrics(this)
        val ascent = -line.ascent
        val descent = line.descent
        metrics?.let {
            // Java exposes no font bounding box; these ratios are Roboto's top/ascent and bottom/descent.
            it.ascent = ascent
            it.descent = descent
            it.top = ascent * TOP_RATIO
            it.bottom = descent * BOTTOM_RATIO
            it.leading = line.leading
        }
        return descent - ascent + line.leading
    }

    fun getFontMetrics(): FontMetrics = FontMetrics().also { getFontMetrics(it) }

    fun getFontMetricsInt(metrics: FontMetricsInt?): Int {
        val f = getFontMetrics()
        metrics?.let {
            it.top = floor(f.top).toInt()
            it.ascent = f.ascent.roundToInt()
            it.descent = f.descent.roundToInt()
            it.bottom = ceil(f.bottom).toInt()
            it.leading = f.leading.roundToInt()
        }
        return f.descent.roundToInt() - f.ascent.roundToInt() + f.leading.roundToInt()
    }

    fun getFontMetricsInt(): FontMetricsInt = FontMetricsInt().also { getFontMetricsInt(it) }

    fun getFontSpacing(): Float = getFontMetrics(null)
    fun ascent(): Float = getFontMetrics().ascent
    fun descent(): Float = getFontMetrics().descent

    fun hasGlyph(string: String): Boolean = string.isNotEmpty() && TextShaping.canDisplay(string, this)

    /** Color with the color filter applied, as ARGB. */
    internal fun filteredColor(argb: Int = color): Int = colorFilterValue?.filter(argb) ?: argb

    internal fun awtStroke(): BasicStroke = BasicStroke(
        if (strokeWidth > 0f) strokeWidth else 1f,
        when (strokeCap) {
            Cap.BUTT -> BasicStroke.CAP_BUTT
            Cap.ROUND -> BasicStroke.CAP_ROUND
            Cap.SQUARE -> BasicStroke.CAP_SQUARE
        },
        when (strokeJoin) {
            Join.MITER -> BasicStroke.JOIN_MITER
            Join.ROUND -> BasicStroke.JOIN_ROUND
            Join.BEVEL -> BasicStroke.JOIN_BEVEL
        },
        strokeMiter.coerceAtLeast(1f),
    )

    internal fun composite(alpha: Float = 1f): Composite {
        val rule = when ((xfermodeValue as? PorterDuffXfermode)?.mode) {
            PorterDuff.Mode.CLEAR -> AlphaComposite.CLEAR
            PorterDuff.Mode.SRC -> AlphaComposite.SRC
            PorterDuff.Mode.DST -> AlphaComposite.DST
            PorterDuff.Mode.DST_OVER -> AlphaComposite.DST_OVER
            PorterDuff.Mode.SRC_IN -> AlphaComposite.SRC_IN
            PorterDuff.Mode.DST_IN -> AlphaComposite.DST_IN
            PorterDuff.Mode.SRC_OUT -> AlphaComposite.SRC_OUT
            PorterDuff.Mode.DST_OUT -> AlphaComposite.DST_OUT
            PorterDuff.Mode.SRC_ATOP -> AlphaComposite.SRC_ATOP
            PorterDuff.Mode.DST_ATOP -> AlphaComposite.DST_ATOP
            PorterDuff.Mode.XOR -> AlphaComposite.XOR
            else -> AlphaComposite.SRC_OVER
        }
        return AlphaComposite.getInstance(rule, alpha)
    }

    internal fun textAttributes(): Map<TextAttribute, Any> = buildMap {
        if (isUnderlineText) put(TextAttribute.UNDERLINE, TextAttribute.UNDERLINE_ON)
        if (isStrikeThruText) put(TextAttribute.STRIKETHROUGH, TextAttribute.STRIKETHROUGH_ON)
        if (letterSpacing != 0f) put(TextAttribute.TRACKING, letterSpacing)
    }

    companion object {
        const val ANTI_ALIAS_FLAG = 0x01
        const val FILTER_BITMAP_FLAG = 0x02
        const val DITHER_FLAG = 0x04
        const val UNDERLINE_TEXT_FLAG = 0x08
        const val STRIKE_THRU_TEXT_FLAG = 0x10
        const val FAKE_BOLD_TEXT_FLAG = 0x20
        const val LINEAR_TEXT_FLAG = 0x40
        const val SUBPIXEL_TEXT_FLAG = 0x80

        private const val TOP_RATIO = 1.14f
        private const val BOTTOM_RATIO = 1.11f
    }
}

open class Xfermode
object PorterDuff {
    enum class Mode { CLEAR, SRC, DST, SRC_OVER, DST_OVER, SRC_IN, DST_IN, SRC_OUT, DST_OUT, MULTIPLY, SRC_ATOP, DST_ATOP, XOR }
}
class PorterDuffXfermode(val mode: PorterDuff.Mode) : Xfermode()

open class ColorFilter {
    internal open fun filter(argb: Int): Int = argb
}

/** Only the tinting modes used on flat colors; other modes leave the color alone. */
open class PorterDuffColorFilter(private val tint: Int, private val mode: PorterDuff.Mode) : ColorFilter() {
    override fun filter(argb: Int): Int = when (mode) {
        PorterDuff.Mode.SRC -> tint
        PorterDuff.Mode.SRC_IN, PorterDuff.Mode.SRC_ATOP -> {
            val alpha = Color.alpha(tint) * Color.alpha(argb) / 255
            (tint and 0x00FFFFFF) or (alpha shl 24)
        }
        PorterDuff.Mode.MULTIPLY -> Color.argb(
            Color.alpha(argb) * Color.alpha(tint) / 255,
            Color.red(argb) * Color.red(tint) / 255,
            Color.green(argb) * Color.green(tint) / 255,
            Color.blue(argb) * Color.blue(tint) / 255,
        )
        else -> argb
    }
}

/** A 4x5 row-major matrix over R, G, B, A with offsets in 0..255, as on Android. */
class ColorMatrix() {
    private val m = FloatArray(20)

    init {
        reset()
    }

    constructor(src: FloatArray) : this() {
        set(src)
    }

    constructor(src: ColorMatrix) : this() {
        set(src)
    }

    fun getArray(): FloatArray = m
    fun reset() {
        m.fill(0f)
        m[0] = 1f
        m[6] = 1f
        m[12] = 1f
        m[18] = 1f
    }
    fun set(src: FloatArray) {
        src.copyInto(m, endIndex = 20)
    }
    fun set(src: ColorMatrix) = set(src.m)

    fun setScale(rScale: Float, gScale: Float, bScale: Float, aScale: Float) {
        m.fill(0f)
        m[0] = rScale
        m[6] = gScale
        m[12] = bScale
        m[18] = aScale
    }

    fun setSaturation(sat: Float) {
        reset()
        val inverse = 1f - sat
        val r = 0.213f * inverse
        val g = 0.715f * inverse
        val b = 0.072f * inverse
        floatArrayOf(r + sat, g, b).copyInto(m, 0)
        floatArrayOf(r, g + sat, b).copyInto(m, 5)
        floatArrayOf(r, g, b + sat).copyInto(m, 10)
    }

    fun setConcat(matA: ColorMatrix, matB: ColorMatrix) {
        val a = matA.m.copyOf()
        val b = matB.m.copyOf()
        for (row in 0..3) {
            for (col in 0..4) {
                var value = 0f
                for (k in 0..3) value += a[row * 5 + k] * b[k * 5 + col]
                if (col == 4) value += a[row * 5 + 4]
                m[row * 5 + col] = value
            }
        }
    }
    fun preConcat(prematrix: ColorMatrix) = setConcat(this, prematrix)
    fun postConcat(postmatrix: ColorMatrix) = setConcat(postmatrix, this)
}

class ColorMatrixColorFilter(matrix: ColorMatrix) : ColorFilter() {
    private val m = matrix.getArray().copyOf()

    constructor(array: FloatArray) : this(ColorMatrix(array))

    override fun filter(argb: Int): Int {
        val r = Color.red(argb)
        val g = Color.green(argb)
        val b = Color.blue(argb)
        val a = Color.alpha(argb)
        fun row(i: Int): Int =
            (m[i] * r + m[i + 1] * g + m[i + 2] * b + m[i + 3] * a + m[i + 4]).roundToInt().coerceIn(0, 255)
        return Color.argb(row(15), row(0), row(5), row(10))
    }
}
