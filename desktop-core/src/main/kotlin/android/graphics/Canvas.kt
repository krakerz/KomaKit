@file:Suppress("unused")

package android.graphics

import java.awt.AlphaComposite
import java.awt.Graphics2D
import java.awt.RenderingHints
import java.awt.Shape
import java.awt.geom.AffineTransform
import java.awt.geom.Arc2D
import java.awt.geom.Area
import java.awt.geom.Ellipse2D
import java.awt.geom.Line2D
import java.awt.geom.Rectangle2D
import java.awt.geom.RoundRectangle2D
import java.awt.image.BufferedImage
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt
import java.awt.Color as AwtColor

open class Canvas @JvmOverloads constructor(private var bitmap: Bitmap? = null) {
    /** [clip] is in bitmap coordinates, so later transforms don't move it. */
    private class State(val matrix: AffineTransform, var clip: Area?) {
        fun copy() = State(AffineTransform(matrix), clip?.let { Area(it) })
    }

    private var state = State(AffineTransform(), null)
    private val saved = ArrayDeque<State>()

    fun setBitmap(bitmap: Bitmap?) {
        this.bitmap = bitmap
        state = State(AffineTransform(), null)
        saved.clear()
    }

    fun getWidth(): Int = bitmap?.width ?: 0
    fun getHeight(): Int = bitmap?.height ?: 0

    fun save(): Int {
        saved.addLast(state.copy())
        return saved.size
    }

    fun restore() {
        state = saved.removeLastOrNull() ?: throw IllegalStateException("Underflow in restore")
    }

    fun getSaveCount(): Int = saved.size + 1

    fun restoreToCount(saveCount: Int) {
        require(saveCount >= 1) { "Underflow in restoreToCount" }
        while (getSaveCount() > saveCount) restore()
    }

    fun translate(dx: Float, dy: Float) = state.matrix.translate(dx.toDouble(), dy.toDouble())
    fun scale(sx: Float, sy: Float) = state.matrix.scale(sx.toDouble(), sy.toDouble())
    fun scale(sx: Float, sy: Float, px: Float, py: Float) {
        translate(px, py)
        scale(sx, sy)
        translate(-px, -py)
    }
    fun rotate(degrees: Float) = state.matrix.rotate(Math.toRadians(degrees.toDouble()))
    fun rotate(degrees: Float, px: Float, py: Float) =
        state.matrix.rotate(Math.toRadians(degrees.toDouble()), px.toDouble(), py.toDouble())
    fun skew(sx: Float, sy: Float) =
        state.matrix.concatenate(AffineTransform(1.0, sy.toDouble(), sx.toDouble(), 1.0, 0.0, 0.0))
    fun concat(matrix: Matrix?) {
        if (matrix != null) state.matrix.concatenate(matrix.toAffineTransform())
    }
    fun setMatrix(matrix: Matrix?) = state.matrix.setTransform(matrix?.toAffineTransform() ?: AffineTransform())

    private fun clip(shape: Shape): Boolean {
        val area = Area(state.matrix.createTransformedShape(shape))
        state.clip?.let { area.intersect(it) }
        state.clip = area
        return !area.isEmpty
    }

    fun clipRect(left: Float, top: Float, right: Float, bottom: Float): Boolean = clip(box(left, top, right, bottom))
    fun clipRect(left: Int, top: Int, right: Int, bottom: Int): Boolean =
        clipRect(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
    fun clipRect(rect: Rect): Boolean = clipRect(rect.left, rect.top, rect.right, rect.bottom)
    fun clipRect(rect: RectF): Boolean = clipRect(rect.left, rect.top, rect.right, rect.bottom)
    fun clipPath(path: Path): Boolean = clip(path.shape)

    fun getClipBounds(bounds: Rect): Boolean {
        val device: Shape = state.clip ?: Rectangle2D.Float(0f, 0f, getWidth().toFloat(), getHeight().toFloat())
        val local = if (state.matrix.determinant == 0.0) {
            Rectangle2D.Float()
        } else {
            state.matrix.createInverse().createTransformedShape(device).bounds2D
        }
        bounds.set(
            floor(local.minX).toInt(),
            floor(local.minY).toInt(),
            ceil(local.maxX).toInt(),
            ceil(local.maxY).toInt(),
        )
        return !bounds.isEmpty()
    }

    /** Runs [block] on the bitmap with this canvas's clip and transform and [paint]'s settings. */
    internal fun render(paint: Paint?, block: (Graphics2D) -> Unit) {
        val img = bitmap?.image ?: return
        val g = img.createGraphics()
        try {
            state.clip?.let { g.clip(it) }
            g.transform(state.matrix)
            if (paint != null) {
                if (paint.isAntiAlias) {
                    g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
                    g.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, RenderingHints.VALUE_TEXT_ANTIALIAS_ON)
                }
                g.setRenderingHint(RenderingHints.KEY_FRACTIONALMETRICS, RenderingHints.VALUE_FRACTIONALMETRICS_ON)
                if (paint.isFilterBitmap) {
                    g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR)
                }
                g.color = AwtColor(paint.filteredColor(), true)
                g.stroke = paint.awtStroke()
                g.composite = paint.composite()
            }
            block(g)
        } finally {
            g.dispose()
        }
    }

    private fun paintShape(shape: Shape, paint: Paint) = render(paint) { g ->
        if (paint.style != Paint.Style.STROKE) g.fill(shape)
        if (paint.style != Paint.Style.FILL) g.draw(shape)
    }

    private fun box(left: Float, top: Float, right: Float, bottom: Float) =
        Rectangle2D.Float(left, top, right - left, bottom - top)

    private fun image(src: Bitmap, paint: Paint?, draw: (Graphics2D, BufferedImage) -> Unit) {
        val filter = paint?.getColorFilter()
        val source = if (filter == null) {
            src.image
        } else {
            val pixels = src.image.getRGB(0, 0, src.width, src.height, null, 0, src.width)
            for (i in pixels.indices) pixels[i] = filter.filter(pixels[i])
            BufferedImage(src.width, src.height, BufferedImage.TYPE_INT_ARGB).also {
                it.setRGB(0, 0, src.width, src.height, pixels, 0, src.width)
            }
        }
        render(paint) { g ->
            if (paint != null) g.composite = paint.composite(paint.alpha / 255f)
            draw(g, source)
        }
    }

    fun drawBitmap(src: Bitmap, srcRect: Rect?, dstRect: Rect, paint: Paint?) = image(src, paint) { g, img ->
        val from = srcRect ?: Rect(0, 0, src.width, src.height)
        g.drawImage(
            img,
            dstRect.left, dstRect.top, dstRect.right, dstRect.bottom,
            from.left, from.top, from.right, from.bottom,
            null,
        )
    }

    fun drawBitmap(src: Bitmap, srcRect: Rect?, dstRect: RectF, paint: Paint?) {
        val rounded = Rect(
            dstRect.left.roundToInt(),
            dstRect.top.roundToInt(),
            dstRect.right.roundToInt(),
            dstRect.bottom.roundToInt(),
        )
        drawBitmap(src, srcRect, rounded, paint)
    }

    fun drawBitmap(src: Bitmap, left: Float, top: Float, paint: Paint?) = image(src, paint) { g, img ->
        g.drawImage(img, left.roundToInt(), top.roundToInt(), null)
    }

    fun drawBitmap(src: Bitmap, matrix: Matrix, paint: Paint?) = image(src, paint) { g, img ->
        g.drawImage(img, matrix.toAffineTransform(), null)
    }

    private fun flood(color: Int, composite: AlphaComposite) = render(null) { g ->
        g.transform = AffineTransform()
        g.composite = composite
        g.color = AwtColor(color, true)
        g.fillRect(0, 0, getWidth(), getHeight())
    }

    fun drawColor(color: Int) = flood(color, AlphaComposite.SrcOver)

    fun drawColor(color: Int, mode: PorterDuff.Mode) {
        val paint = Paint().apply { setXfermode(PorterDuffXfermode(mode)) }
        flood(color, paint.composite() as AlphaComposite)
    }

    fun drawARGB(a: Int, r: Int, g: Int, b: Int) = drawColor(Color.argb(a, r, g, b))
    fun drawRGB(r: Int, g: Int, b: Int) = drawColor(Color.rgb(r, g, b))

    fun drawPaint(paint: Paint) = render(paint) { g ->
        g.transform = AffineTransform()
        g.fillRect(0, 0, getWidth(), getHeight())
    }

    fun drawRect(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) =
        paintShape(box(left, top, right, bottom), paint)

    fun drawRect(rect: Rect, paint: Paint) =
        drawRect(rect.left.toFloat(), rect.top.toFloat(), rect.right.toFloat(), rect.bottom.toFloat(), paint)

    fun drawRect(rect: RectF, paint: Paint) = drawRect(rect.left, rect.top, rect.right, rect.bottom, paint)

    fun drawRoundRect(left: Float, top: Float, right: Float, bottom: Float, rx: Float, ry: Float, paint: Paint) =
        paintShape(RoundRectangle2D.Float(left, top, right - left, bottom - top, rx * 2, ry * 2), paint)

    fun drawRoundRect(rect: RectF, rx: Float, ry: Float, paint: Paint) =
        drawRoundRect(rect.left, rect.top, rect.right, rect.bottom, rx, ry, paint)

    fun drawOval(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) =
        paintShape(Ellipse2D.Float(left, top, right - left, bottom - top), paint)

    fun drawOval(oval: RectF, paint: Paint) = drawOval(oval.left, oval.top, oval.right, oval.bottom, paint)

    fun drawCircle(cx: Float, cy: Float, radius: Float, paint: Paint) =
        drawOval(cx - radius, cy - radius, cx + radius, cy + radius, paint)

    fun drawArc(oval: RectF, startAngle: Float, sweepAngle: Float, useCenter: Boolean, paint: Paint) = paintShape(
        Arc2D.Float(
            oval.left,
            oval.top,
            oval.width(),
            oval.height(),
            -startAngle,
            -sweepAngle,
            if (useCenter) Arc2D.PIE else Arc2D.OPEN,
        ),
        paint,
    )

    fun drawLine(startX: Float, startY: Float, stopX: Float, stopY: Float, paint: Paint) = render(paint) { g ->
        g.draw(Line2D.Float(startX, startY, stopX, stopY))
    }

    fun drawLines(pts: FloatArray, paint: Paint) {
        for (i in 0 until pts.size - 3 step 4) drawLine(pts[i], pts[i + 1], pts[i + 2], pts[i + 3], paint)
    }

    fun drawPoint(x: Float, y: Float, paint: Paint) = render(paint) { g ->
        val size = paint.strokeWidth.coerceAtLeast(1f)
        g.fill(Rectangle2D.Float(x - size / 2, y - size / 2, size, size))
    }

    fun drawPath(path: Path, paint: Paint) = paintShape(path.shape, paint)

    fun drawText(text: String, x: Float, y: Float, paint: Paint) {
        val layout = TextShaping.layout(text, paint) ?: return
        val left = when (paint.textAlign) {
            Paint.Align.LEFT -> x
            Paint.Align.CENTER -> x - layout.advance / 2
            Paint.Align.RIGHT -> x - layout.advance
        }
        render(paint) { g ->
            if (paint.style != Paint.Style.STROKE) layout.draw(g, left, y)
            if (paint.style != Paint.Style.FILL) {
                g.draw(layout.getOutline(AffineTransform.getTranslateInstance(left.toDouble(), y.toDouble())))
            }
        }
    }

    fun drawText(text: String, start: Int, end: Int, x: Float, y: Float, paint: Paint) =
        drawText(text.substring(start, end), x, y, paint)

    fun drawText(text: CharSequence, start: Int, end: Int, x: Float, y: Float, paint: Paint) =
        drawText(text.subSequence(start, end).toString(), x, y, paint)

    fun drawText(text: CharArray, index: Int, count: Int, x: Float, y: Float, paint: Paint) =
        drawText(String(text, index, count), x, y, paint)
}
