package eu.kanade.tachiyomi.ui.reader.plugin

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PointF
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.RectF
import android.os.SystemClock
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.view.View
import rie_zel.komakit.plugin.api.model.NormalizedRect

private const val ACCENT_LIGHT_BLUE = 0xFF7EC8E3.toInt()
private const val ACCENT_OUTLINE = 0x887EC8E3.toInt()
private const val FAILED_DOT_COLOR = 0xFFE57373.toInt()
private const val FALLBACK_SCRIM_COLOR = 0xCCFFFFFF.toInt()

class PluginOverlayView(context: Context) : View(context) {

    var mapper: OverlayMapper? = null

    var showBorders: Boolean = true
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    var prefetchProgress: PrefetchProgress? = null
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    private var state: PageOverlayState = PageOverlayState.Hidden
    private val rect = RectF()
    private val patchRect = RectF()
    private val point = PointF()

    private val density = context.resources.displayMetrics.density
    private val scaledDensity = context.resources.displayMetrics.scaledDensity

    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val maskPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var lastMaskColor: Int? = null

    private val scrimPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
        color = FALLBACK_SCRIM_COLOR
    }
    private val outlinePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.5f * density
        color = ACCENT_OUTLINE
    }
    private val dotPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val dotRingPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.5f * density
        color = Color.WHITE
    }
    private val progressArcPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 2f * density
        strokeCap = Paint.Cap.ROUND
        color = ACCENT_LIGHT_BLUE
    }
    private val progressTrackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 2f * density
        color = 0x55FFFFFF
    }
    private val progressRect = RectF()
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG)

    private val layoutCache = HashMap<String, CachedLayout>()
    private val verticalColumns = ArrayList<String>()

    init {
        isClickable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    fun setState(state: PageOverlayState) {
        if (this.state !== state) {
            layoutCache.clear()
        }
        this.state = state
        invalidate()
    }

    fun hitTest(x: Float, y: Float): RenderBox? {
        val ready = state as? PageOverlayState.Ready ?: return null
        return ready.boxes.lastOrNull { box -> mapNormalized(box.box.rect, rect) && rect.contains(x, y) }
    }

    fun hitTestRetryDot(x: Float, y: Float): Boolean {
        if (prefetchProgress != null || width <= 0 || height <= 0) return false
        val isRetryable = state is PageOverlayState.Failed || (state as? PageOverlayState.Ready)?.partial == true
        if (!isRetryable) return false
        val cx = width - 16f * density
        val cy = 16f * density
        val hitRadius = 24f * density
        val dx = x - cx
        val dy = y - cy
        return dx * dx + dy * dy <= hitRadius * hitRadius
    }

    fun redraw() = invalidate()

    override fun onDraw(canvas: Canvas) {
        when (val current = state) {
            PageOverlayState.Hidden -> return
            PageOverlayState.Processing -> {
                drawStatusDot(canvas, ACCENT_LIGHT_BLUE)
                drawCompactProgressRing(canvas)
            }
            is PageOverlayState.Failed -> {
                drawStatusDot(canvas, FAILED_DOT_COLOR)
                if (prefetchProgress != null) {
                    drawCompactProgressRing(canvas)
                }
            }
            is PageOverlayState.Ready -> {
                current.boxes.forEach { renderBox ->
                    if (mapNormalized(renderBox.box.rect, rect)) {
                        drawBox(canvas, renderBox)
                    }
                }
                if (prefetchProgress != null) {
                    drawStatusDot(canvas, ACCENT_LIGHT_BLUE)
                    drawCompactProgressRing(canvas)
                } else if (current.partial) {
                    drawStatusDot(canvas, FAILED_DOT_COLOR)
                }
            }
        }
    }

    private fun drawStatusDot(canvas: Canvas, color: Int) {
        val radius = 5f * density
        val cx = width - 16f * density
        val cy = 16f * density
        if (cx <= 0f || cy <= 0f) return
        dotPaint.color = color
        canvas.drawCircle(cx, cy, radius, dotPaint)
        canvas.drawCircle(cx, cy, radius, dotRingPaint)
    }

    private fun drawCompactProgressRing(canvas: Canvas) {
        val cx = width - 16f * density
        val cy = 16f * density
        if (cx <= 0f || cy <= 0f) return
        val ringRadius = 8.5f * density
        progressRect.set(cx - ringRadius, cy - ringRadius, cx + ringRadius, cy + ringRadius)
        canvas.drawArc(progressRect, 0f, 360f, false, progressTrackPaint)
        val progress = prefetchProgress
        if (progress != null && progress.total > 0) {
            val sweep = (360f * progress.completed / progress.total).coerceIn(0f, 360f)
            if (sweep > 0f) {
                canvas.drawArc(progressRect, -90f, sweep, false, progressArcPaint)
            }
        } else {
            val startAngle = (SystemClock.uptimeMillis() % 900L) * 360f / 900f - 90f
            canvas.drawArc(progressRect, startAngle, 220f, false, progressArcPaint)
            postInvalidateOnAnimation()
        }
    }

    private fun drawBox(canvas: Canvas, renderBox: RenderBox) {
        val box = renderBox.box
        // The controller recycles cached bitmaps when the reader closes; a late frame must skip them
        val mask = renderBox.mask?.takeUnless { it.isRecycled }
        val patch = renderBox.patch?.takeUnless { it.isRecycled }

        if (mask != null) {
            val bgColor = box.style.backgroundColor ?: Color.WHITE
            if (lastMaskColor != bgColor) {
                maskPaint.colorFilter = PorterDuffColorFilter(bgColor, PorterDuff.Mode.SRC_IN)
                lastMaskColor = bgColor
            }
            canvas.drawBitmap(mask, null, rect, maskPaint)
        }

        if (patch != null) {
            val targetRect = if (box.patchRect != null && mapNormalized(box.patchRect!!, patchRect)) {
                patchRect
            } else {
                rect
            }
            canvas.drawBitmap(patch, null, targetRect, bitmapPaint)
        }

        if (mask == null && patch == null) {
            scrimPaint.color = box.style.backgroundColor ?: FALLBACK_SCRIM_COLOR
            canvas.drawRoundRect(rect, 4f * density, 4f * density, scrimPaint)
        }

        if (showBorders) {
            canvas.drawRoundRect(rect, 4f * density, 4f * density, outlinePaint)
        }

        if (!box.style.drawText) return

        val text = (box.translatedText ?: box.originalText).trim()
        if (text.isEmpty() || rect.width() <= 4f || rect.height() <= 4f) return

        val pad = minOf(rect.width(), rect.height()) * 0.06f
        val availW = (rect.width() - 2f * pad).toInt().coerceAtLeast(1)
        val availH = (rect.height() - 2f * pad).toInt().coerceAtLeast(1)
        textPaint.color = box.style.textColor ?: Color.BLACK

        if (box.style.vertical) {
            drawVerticalText(canvas, text, box.style.fontScale, pad, availW, availH)
        } else {
            drawHorizontalText(canvas, renderBox.pluginId + ":" + box.id, text, box.style.fontScale, pad, availW, availH)
        }
    }

    private fun drawHorizontalText(
        canvas: Canvas,
        cacheKey: String,
        text: String,
        fontScale: Float,
        pad: Float,
        availW: Int,
        availH: Int,
    ) {
        val cached = layoutCache[cacheKey]
        val entry = if (cached != null && cached.width == availW && cached.height == availH && cached.text == text) {
            cached
        } else {
            val fitted = fitHorizontalLayout(text, fontScale, availW, availH)
            // StaticLayout holds a reference to the shared textPaint, so restore its fitted size on every draw.
            CachedLayout(availW, availH, text, textPaint.textSize, fitted).also {
                layoutCache[cacheKey] = it
            }
        }

        textPaint.textSize = entry.textSize
        val layout = entry.layout

        val dx = rect.left + pad
        val dy = rect.top + pad + ((availH - layout.height).coerceAtLeast(0) / 2f)
        canvas.save()
        canvas.clipRect(rect)
        canvas.translate(dx, dy)
        layout.draw(canvas)
        canvas.restore()
    }

    private fun fitHorizontalLayout(text: String, fontScale: Float, availW: Int, availH: Int): StaticLayout {
        val minPx = 8f * scaledDensity
        val maxPx = (18f * scaledDensity * fontScale.coerceIn(0.5f, 3f)).coerceAtLeast(minPx)
        var size = maxPx
        var layout = buildStaticLayout(text, availW, size)
        // Shrink also while a word is wider than the box: StaticLayout would split it mid-word.
        while ((layout.height > availH || widestWord(text) > availW) && size > minPx) {
            size = (size * 0.88f).coerceAtLeast(minPx)
            layout = buildStaticLayout(text, availW, size)
            if (size == minPx) break
        }
        return layout
    }

    /** Width of the longest word at the paint's current text size. */
    private fun widestWord(text: String): Float =
        text.split(' ', '\n', '\t').maxOfOrNull { textPaint.measureText(it) } ?: 0f

    private fun buildStaticLayout(text: String, width: Int, textSizePx: Float): StaticLayout {
        textPaint.textSize = textSizePx
        return StaticLayout.Builder.obtain(text, 0, text.length, textPaint, width)
            .setAlignment(Layout.Alignment.ALIGN_CENTER)
            .setIncludePad(false)
            .build()
    }

    private fun drawVerticalText(
        canvas: Canvas,
        text: String,
        fontScale: Float,
        pad: Float,
        availW: Int,
        availH: Int,
    ) {
        val minPx = 8f * scaledDensity
        var size = (16f * scaledDensity * fontScale.coerceIn(0.5f, 3f)).coerceAtLeast(minPx)
        while (true) {
            val charH = size * 1.15f
            val colW = size * 1.2f
            val charsPerCol = (availH / charH).toInt().coerceAtLeast(1)
            fillVerticalColumns(text, charsPerCol)
            if (verticalColumns.size * colW <= availW || size <= minPx) {
                textPaint.textSize = size
                textPaint.textAlign = Paint.Align.CENTER
                val totalColsW = verticalColumns.size * colW
                val startX = rect.right - pad - ((availW - totalColsW).coerceAtLeast(0f) / 2f) - colW / 2f
                canvas.save()
                canvas.clipRect(rect)
                for (colIdx in 0 until verticalColumns.size) {
                    val col = verticalColumns[colIdx]
                    val x = startX - colIdx * colW
                    val colH = col.length * charH
                    val startY = rect.top + pad + ((availH - colH).coerceAtLeast(0f) / 2f) + size
                    for (charIdx in col.indices) {
                        canvas.drawText(col, charIdx, charIdx + 1, x, startY + charIdx * charH, textPaint)
                    }
                }
                canvas.restore()
                textPaint.textAlign = Paint.Align.LEFT
                return
            }
            size = (size * 0.88f).coerceAtLeast(minPx)
        }
    }

    private fun fillVerticalColumns(text: String, charsPerCol: Int) {
        verticalColumns.clear()
        val lines = text.split('\n')
        for (line in lines) {
            val trimmed = line.trim()
            if (trimmed.isEmpty()) continue
            var i = 0
            while (i < trimmed.length) {
                val end = (i + charsPerCol).coerceAtMost(trimmed.length)
                verticalColumns.add(trimmed.substring(i, end))
                i = end
            }
        }
    }

    private fun mapNormalized(norm: NormalizedRect, out: RectF): Boolean {
        val m = mapper ?: return false
        if (!m.toView(norm.left, norm.top, point)) return false
        val left = point.x
        val top = point.y
        if (!m.toView(norm.right, norm.bottom, point)) return false
        out.set(minOf(left, point.x), minOf(top, point.y), maxOf(left, point.x), maxOf(top, point.y))
        return true
    }

    private class CachedLayout(
        val width: Int,
        val height: Int,
        val text: String,
        val textSize: Float,
        val layout: StaticLayout,
    )
}
