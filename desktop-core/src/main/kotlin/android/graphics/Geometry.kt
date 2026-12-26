@file:Suppress("unused")

package android.graphics

import java.awt.geom.AffineTransform
import java.awt.geom.Point2D
import kotlin.math.max
import kotlin.math.min

class Rect @JvmOverloads constructor(
    @JvmField var left: Int = 0,
    @JvmField var top: Int = 0,
    @JvmField var right: Int = 0,
    @JvmField var bottom: Int = 0,
) {
    constructor(src: Rect) : this(src.left, src.top, src.right, src.bottom)

    fun width(): Int = right - left
    fun height(): Int = bottom - top
    fun isEmpty(): Boolean = left >= right || top >= bottom
    fun centerX(): Int = (left + right) shr 1
    fun centerY(): Int = (top + bottom) shr 1
    fun exactCenterX(): Float = (left + right) * 0.5f
    fun exactCenterY(): Float = (top + bottom) * 0.5f
    fun set(left: Int, top: Int, right: Int, bottom: Int) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }
    fun set(src: Rect) = set(src.left, src.top, src.right, src.bottom)
    fun setEmpty() = set(0, 0, 0, 0)
    fun inset(dx: Int, dy: Int) = set(left + dx, top + dy, right - dx, bottom - dy)
    fun offset(dx: Int, dy: Int) = set(left + dx, top + dy, right + dx, bottom + dy)
    fun contains(x: Int, y: Int): Boolean = !isEmpty() && x >= left && x < right && y >= top && y < bottom
    fun intersect(left: Int, top: Int, right: Int, bottom: Int): Boolean {
        if (this.left >= right || left >= this.right || this.top >= bottom || top >= this.bottom) return false
        set(max(this.left, left), max(this.top, top), min(this.right, right), min(this.bottom, bottom))
        return true
    }
    fun intersect(r: Rect): Boolean = intersect(r.left, r.top, r.right, r.bottom)
    fun union(r: Rect) {
        if (r.isEmpty()) return
        if (isEmpty()) return set(r)
        set(min(left, r.left), min(top, r.top), max(right, r.right), max(bottom, r.bottom))
    }

    override fun equals(other: Any?): Boolean =
        other is Rect && left == other.left && top == other.top && right == other.right && bottom == other.bottom
    override fun hashCode(): Int = 31 * (31 * (31 * left + top) + right) + bottom
    override fun toString(): String = "Rect($left, $top - $right, $bottom)"
}

class RectF @JvmOverloads constructor(
    @JvmField var left: Float = 0f,
    @JvmField var top: Float = 0f,
    @JvmField var right: Float = 0f,
    @JvmField var bottom: Float = 0f,
) {
    constructor(src: Rect) : this(src.left.toFloat(), src.top.toFloat(), src.right.toFloat(), src.bottom.toFloat())
    constructor(src: RectF) : this(src.left, src.top, src.right, src.bottom)

    fun width(): Float = right - left
    fun height(): Float = bottom - top
    fun isEmpty(): Boolean = left >= right || top >= bottom
    fun centerX(): Float = (left + right) * 0.5f
    fun centerY(): Float = (top + bottom) * 0.5f
    fun set(left: Float, top: Float, right: Float, bottom: Float) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }
    fun set(src: RectF) = set(src.left, src.top, src.right, src.bottom)
    fun set(src: Rect) = set(src.left.toFloat(), src.top.toFloat(), src.right.toFloat(), src.bottom.toFloat())
    fun setEmpty() = set(0f, 0f, 0f, 0f)
    fun inset(dx: Float, dy: Float) = set(left + dx, top + dy, right - dx, bottom - dy)
    fun offset(dx: Float, dy: Float) = set(left + dx, top + dy, right + dx, bottom + dy)
    fun contains(x: Float, y: Float): Boolean = !isEmpty() && x >= left && x < right && y >= top && y < bottom
}

class Point {
    @JvmField var x: Int = 0

    @JvmField var y: Int = 0

    constructor()
    constructor(x: Int, y: Int) {
        set(x, y)
    }
    constructor(src: Point) : this(src.x, src.y)

    fun set(x: Int, y: Int) {
        this.x = x
        this.y = y
    }
    fun offset(dx: Int, dy: Int) = set(x + dx, y + dy)
    fun negate() = set(-x, -y)
    fun equals(x: Int, y: Int): Boolean = this.x == x && this.y == y
    override fun equals(other: Any?): Boolean = other is Point && equals(other.x, other.y)
    override fun hashCode(): Int = 31 * x + y
    override fun toString(): String = "Point($x, $y)"
}

class PointF {
    @JvmField var x: Float = 0f

    @JvmField var y: Float = 0f

    constructor()
    constructor(x: Float, y: Float) {
        set(x, y)
    }

    fun set(x: Float, y: Float) {
        this.x = x
        this.y = y
    }
    fun offset(dx: Float, dy: Float) = set(x + dx, y + dy)
}

object Color {
    const val BLACK = 0xFF000000.toInt()
    const val DKGRAY = 0xFF444444.toInt()
    const val GRAY = 0xFF888888.toInt()
    const val LTGRAY = 0xFFCCCCCC.toInt()
    const val WHITE = 0xFFFFFFFF.toInt()
    const val TRANSPARENT = 0x00000000
    const val RED = 0xFFFF0000.toInt()
    const val GREEN = 0xFF00FF00.toInt()
    const val BLUE = 0xFF0000FF.toInt()
    const val YELLOW = 0xFFFFFF00.toInt()
    const val CYAN = 0xFF00FFFF.toInt()
    const val MAGENTA = 0xFFFF00FF.toInt()

    private val NAMED = mapOf(
        "black" to BLACK, "darkgray" to DKGRAY, "gray" to GRAY, "lightgray" to LTGRAY, "white" to WHITE,
        "red" to RED, "green" to GREEN, "blue" to BLUE, "yellow" to YELLOW, "cyan" to CYAN, "magenta" to MAGENTA,
        "aqua" to CYAN, "fuchsia" to MAGENTA, "darkgrey" to DKGRAY, "grey" to GRAY, "lightgrey" to LTGRAY,
        "lime" to GREEN, "maroon" to 0xFF800000.toInt(), "navy" to 0xFF000080.toInt(), "olive" to 0xFF808000.toInt(),
        "purple" to 0xFF800080.toInt(), "silver" to 0xFFC0C0C0.toInt(), "teal" to 0xFF008080.toInt(),
    )

    @JvmStatic fun alpha(color: Int): Int = (color ushr 24) and 0xFF

    @JvmStatic fun red(color: Int): Int = (color ushr 16) and 0xFF

    @JvmStatic fun green(color: Int): Int = (color ushr 8) and 0xFF

    @JvmStatic fun blue(color: Int): Int = color and 0xFF

    @JvmStatic fun argb(a: Int, r: Int, g: Int, b: Int): Int =
        ((a and 0xFF) shl 24) or ((r and 0xFF) shl 16) or ((g and 0xFF) shl 8) or (b and 0xFF)

    @JvmStatic fun rgb(r: Int, g: Int, b: Int): Int = argb(255, r, g, b)

    @JvmStatic
    fun parseColor(colorString: String): Int {
        if (colorString.startsWith("#")) {
            val value = colorString.substring(1).toLongOrNull(16)
            if (value != null && colorString.length == 7) return (value or 0xFF000000L).toInt()
            if (value != null && colorString.length == 9) return value.toInt()
        }
        return NAMED[colorString.lowercase()] ?: throw IllegalArgumentException("Unknown color: $colorString")
    }
}

class Matrix() {
    private val delegate = AffineTransform()

    constructor(src: Matrix?) : this() {
        set(src)
    }

    fun set(src: Matrix?) = if (src == null) reset() else delegate.setTransform(src.delegate)
    fun reset() = delegate.setToIdentity()
    fun isIdentity(): Boolean = delegate.isIdentity

    fun setScale(sx: Float, sy: Float) = delegate.setToScale(sx.toDouble(), sy.toDouble())
    fun setTranslate(dx: Float, dy: Float) = delegate.setToTranslation(dx.toDouble(), dy.toDouble())
    fun setRotate(degrees: Float) = delegate.setToRotation(Math.toRadians(degrees.toDouble()))
    fun setRotate(degrees: Float, px: Float, py: Float) =
        delegate.setToRotation(Math.toRadians(degrees.toDouble()), px.toDouble(), py.toDouble())

    fun preTranslate(dx: Float, dy: Float): Boolean = pre(AffineTransform.getTranslateInstance(dx.toDouble(), dy.toDouble()))
    fun preScale(sx: Float, sy: Float): Boolean = pre(AffineTransform.getScaleInstance(sx.toDouble(), sy.toDouble()))
    fun preRotate(degrees: Float): Boolean = pre(AffineTransform.getRotateInstance(Math.toRadians(degrees.toDouble())))

    fun postScale(sx: Float, sy: Float): Boolean = post(AffineTransform.getScaleInstance(sx.toDouble(), sy.toDouble()))

    fun postScale(sx: Float, sy: Float, px: Float, py: Float): Boolean = post(
        AffineTransform.getTranslateInstance(px.toDouble(), py.toDouble()).apply {
            scale(sx.toDouble(), sy.toDouble())
            translate(-px.toDouble(), -py.toDouble())
        },
    )

    fun postRotate(degrees: Float): Boolean = post(AffineTransform.getRotateInstance(Math.toRadians(degrees.toDouble())))

    fun postRotate(degrees: Float, px: Float, py: Float): Boolean =
        post(AffineTransform.getRotateInstance(Math.toRadians(degrees.toDouble()), px.toDouble(), py.toDouble()))

    fun postTranslate(dx: Float, dy: Float): Boolean =
        post(AffineTransform.getTranslateInstance(dx.toDouble(), dy.toDouble()))

    fun mapPoints(pts: FloatArray) {
        for (i in 0 until pts.size - 1 step 2) {
            val p = delegate.transform(Point2D.Float(pts[i], pts[i + 1]), null)
            pts[i] = p.x.toFloat()
            pts[i + 1] = p.y.toFloat()
        }
    }

    fun mapRect(rect: RectF): Boolean {
        val bounds = delegate.createTransformedShape(
            java.awt.geom.Rectangle2D.Float(rect.left, rect.top, rect.width(), rect.height()),
        ).bounds2D
        rect.set(bounds.minX.toFloat(), bounds.minY.toFloat(), bounds.maxX.toFloat(), bounds.maxY.toFloat())
        return delegate.shearX == 0.0 && delegate.shearY == 0.0
    }

    private fun pre(t: AffineTransform): Boolean {
        delegate.concatenate(t)
        return true
    }

    private fun post(t: AffineTransform): Boolean {
        delegate.preConcatenate(t)
        return true
    }

    internal fun toAffineTransform(): AffineTransform = AffineTransform(delegate)
}
