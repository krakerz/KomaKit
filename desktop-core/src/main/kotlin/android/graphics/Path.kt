@file:Suppress("unused")

package android.graphics

import java.awt.geom.Arc2D
import java.awt.geom.Ellipse2D
import java.awt.geom.Path2D
import java.awt.geom.Rectangle2D
import java.awt.geom.RoundRectangle2D

class Path() {
    enum class Direction { CW, CCW }
    enum class FillType { WINDING, EVEN_ODD, INVERSE_WINDING, INVERSE_EVEN_ODD }

    internal val shape = Path2D.Float(Path2D.WIND_NON_ZERO)
    private var fill = FillType.WINDING

    constructor(src: Path?) : this() {
        if (src != null) {
            shape.append(src.shape, false)
            setFillType(src.fill)
        }
    }

    fun getFillType(): FillType = fill
    fun setFillType(ft: FillType) {
        fill = ft
        val evenOdd = ft == FillType.EVEN_ODD || ft == FillType.INVERSE_EVEN_ODD
        shape.windingRule = if (evenOdd) Path2D.WIND_EVEN_ODD else Path2D.WIND_NON_ZERO
    }

    fun isEmpty(): Boolean = shape.currentPoint == null
    fun reset() = shape.reset()
    fun rewind() = shape.reset()

    /** Android starts at (0, 0) when nothing has moved yet. */
    private fun ensureStarted() {
        if (shape.currentPoint == null) shape.moveTo(0f, 0f)
    }

    private fun lastX(): Float = shape.currentPoint?.x?.toFloat() ?: 0f
    private fun lastY(): Float = shape.currentPoint?.y?.toFloat() ?: 0f

    fun moveTo(x: Float, y: Float) = shape.moveTo(x, y)
    fun lineTo(x: Float, y: Float) {
        ensureStarted()
        shape.lineTo(x, y)
    }
    fun quadTo(x1: Float, y1: Float, x2: Float, y2: Float) {
        ensureStarted()
        shape.quadTo(x1, y1, x2, y2)
    }
    fun cubicTo(x1: Float, y1: Float, x2: Float, y2: Float, x3: Float, y3: Float) {
        ensureStarted()
        shape.curveTo(x1, y1, x2, y2, x3, y3)
    }
    fun rMoveTo(dx: Float, dy: Float) = moveTo(lastX() + dx, lastY() + dy)
    fun rLineTo(dx: Float, dy: Float) = lineTo(lastX() + dx, lastY() + dy)
    fun rQuadTo(dx1: Float, dy1: Float, dx2: Float, dy2: Float) {
        val x = lastX()
        val y = lastY()
        quadTo(x + dx1, y + dy1, x + dx2, y + dy2)
    }
    fun rCubicTo(x1: Float, y1: Float, x2: Float, y2: Float, x3: Float, y3: Float) {
        val x = lastX()
        val y = lastY()
        cubicTo(x + x1, y + y1, x + x2, y + y2, x + x3, y + y3)
    }
    fun close() {
        if (!isEmpty()) shape.closePath()
    }

    fun addRect(left: Float, top: Float, right: Float, bottom: Float, dir: Direction) {
        // Direction matters for the winding fill, so the corners are listed by hand.
        shape.moveTo(left, top)
        if (dir == Direction.CW) {
            shape.lineTo(right, top)
            shape.lineTo(right, bottom)
            shape.lineTo(left, bottom)
        } else {
            shape.lineTo(left, bottom)
            shape.lineTo(right, bottom)
            shape.lineTo(right, top)
        }
        shape.closePath()
    }
    fun addRect(rect: RectF, dir: Direction) = addRect(rect.left, rect.top, rect.right, rect.bottom, dir)

    fun addCircle(x: Float, y: Float, radius: Float, dir: Direction) =
        shape.append(Ellipse2D.Float(x - radius, y - radius, radius * 2, radius * 2), false)

    fun addOval(oval: RectF, dir: Direction) =
        shape.append(Ellipse2D.Float(oval.left, oval.top, oval.width(), oval.height()), false)

    fun addRoundRect(rect: RectF, rx: Float, ry: Float, dir: Direction) = shape.append(
        RoundRectangle2D.Float(rect.left, rect.top, rect.width(), rect.height(), rx * 2, ry * 2),
        false,
    )

    fun addPath(src: Path) = shape.append(src.shape, false)

    fun arcTo(oval: RectF, startAngle: Float, sweepAngle: Float, forceMoveTo: Boolean) {
        // Android angles run clockwise, Java's counter-clockwise.
        val arc = Arc2D.Float(oval.left, oval.top, oval.width(), oval.height(), -startAngle, -sweepAngle, Arc2D.OPEN)
        shape.append(arc, !forceMoveTo && !isEmpty())
    }
    fun arcTo(oval: RectF, startAngle: Float, sweepAngle: Float) = arcTo(oval, startAngle, sweepAngle, false)

    fun offset(dx: Float, dy: Float) =
        shape.transform(java.awt.geom.AffineTransform.getTranslateInstance(dx.toDouble(), dy.toDouble()))

    fun transform(matrix: Matrix) = shape.transform(matrix.toAffineTransform())

    fun computeBounds(bounds: RectF, exact: Boolean) {
        val box: Rectangle2D = shape.bounds2D
        bounds.set(box.minX.toFloat(), box.minY.toFloat(), box.maxX.toFloat(), box.maxY.toFloat())
    }
}
