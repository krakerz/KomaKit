@file:Suppress("unused")

package android.text

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.TextShaping
import android.text.style.CharacterStyle
import java.awt.font.LineBreakMeasurer
import java.awt.font.TextAttribute
import java.awt.font.TextLayout
import java.awt.geom.AffineTransform
import java.text.AttributedString
import kotlin.math.roundToInt
import java.awt.Color as AwtColor

/** `from until to` of [source] as printable text carrying the fonts and colors of [paint] and its spans. */
private fun styledText(source: CharSequence, from: Int, to: Int, paint: TextPaint): AttributedString {
    val plain = TextShaping.printable(source.subSequence(from, to).toString())
    val string = AttributedString(plain)
    val spanned = source as? Spanned
    var start = from
    while (start < to) {
        val end = spanned?.nextSpanTransition(start, to, CharacterStyle::class.java) ?: to
        val segment = TextPaint().apply { set(paint) }
        spanned?.getSpans(start, end, CharacterStyle::class.java)
            ?.filter { spanned.getSpanStart(it) < end && spanned.getSpanEnd(it) > start }
            ?.forEach { it.updateDrawState(segment) }
        TextShaping.style(string, plain, start - from, end - from, segment)
        if (segment.color != paint.color) {
            val color = AwtColor(segment.filteredColor(), true)
            string.addAttribute(TextAttribute.FOREGROUND, color, start - from, end - from)
        }
        if (segment.bgColor != 0) {
            val color = AwtColor(segment.bgColor, true)
            string.addAttribute(TextAttribute.BACKGROUND, color, start - from, end - from)
        }
        start = end
    }
    return string
}

abstract class Layout internal constructor(
    private val text: CharSequence,
    private val paint: TextPaint,
    private val width: Int,
    private val alignment: Alignment,
    private val spacingMultiplier: Float,
    private val spacingAdd: Float,
    includePad: Boolean,
    textStart: Int,
    textEnd: Int,
    maxLines: Int,
) {
    enum class Alignment { ALIGN_NORMAL, ALIGN_OPPOSITE, ALIGN_CENTER }

    private class Line(val glyphs: TextLayout?, val start: Int, val top: Int, val baseline: Int, val bottom: Int)

    private class Run(val glyphs: TextLayout?, val start: Int)

    private val lines: List<Line>

    /** Where the text after the last line starts: [textEnd], unless maxLines cut some off. */
    private val linesEnd: Int

    init {
        val runs = wrap(textStart, textEnd)
        val shown = maxLines.coerceAtLeast(1)
        lines = place(runs.take(shown), includePad)
        linesEnd = runs.getOrNull(shown)?.start ?: textEnd
    }

    private fun wrap(from: Int, to: Int): List<Run> {
        val runs = mutableListOf<Run>()
        val plain = text.toString()
        var start = from
        while (true) {
            val newline = plain.indexOf('\n', start).takeIf { it in start until to }
            val end = newline ?: to
            if (start == end || paint.textSize <= 0f) {
                runs += Run(null, start)
            } else {
                val iterator = styledText(text, start, end, paint).iterator
                val measurer = LineBreakMeasurer(iterator, TextShaping.context(paint))
                while (measurer.position < end - start) {
                    val at = start + measurer.position
                    runs += Run(measurer.nextLayout(width.coerceAtLeast(1).toFloat()), at)
                }
            }
            if (newline == null) return runs
            start = newline + 1
        }
    }

    private fun place(runs: List<Run>, includePad: Boolean): List<Line> {
        val metrics = paint.getFontMetricsInt()
        var top = 0
        return runs.mapIndexed { i, run ->
            var above = minOf(metrics.ascent, -(run.glyphs?.ascent?.roundToInt() ?: 0))
            var below = maxOf(metrics.descent, run.glyphs?.descent?.roundToInt() ?: 0)
            val last = i == runs.lastIndex
            if (includePad && i == 0) above += minOf(0, metrics.top - metrics.ascent)
            if (includePad && last) below += maxOf(0, metrics.bottom - metrics.descent)
            val extra = if (last) {
                0
            } else {
                ((below - above) * (spacingMultiplier - 1) + spacingAdd).roundToInt()
            }
            val bottom = top + below - above + extra
            Line(run.glyphs, run.start, top, top - above, bottom).also { top = bottom }
        }
    }

    open fun draw(canvas: Canvas) {
        canvas.render(paint) { g ->
            lines.forEachIndexed { i, line ->
                val glyphs = line.glyphs ?: return@forEachIndexed
                val x = getLineLeft(i)
                val y = line.baseline.toFloat()
                if (paint.style != Paint.Style.STROKE) glyphs.draw(g, x, y)
                if (paint.style != Paint.Style.FILL) {
                    g.draw(glyphs.getOutline(AffineTransform.getTranslateInstance(x.toDouble(), y.toDouble())))
                }
            }
        }
    }

    fun getText(): CharSequence = text
    fun getPaint(): TextPaint = paint
    fun getWidth(): Int = width
    fun getAlignment(): Alignment = alignment
    fun getSpacingMultiplier(): Float = spacingMultiplier
    fun getSpacingAdd(): Float = spacingAdd
    open fun getHeight(): Int = lines.lastOrNull()?.bottom ?: 0
    open fun getLineCount(): Int = lines.size

    fun getLineStart(line: Int): Int = if (line == lines.size) linesEnd else lines[line].start
    fun getLineEnd(line: Int): Int = getLineStart(line + 1)
    fun getLineTop(line: Int): Int = if (line == lines.size) getHeight() else lines[line].top
    fun getLineBottom(line: Int): Int = lines[line].bottom
    fun getLineBaseline(line: Int): Int = lines[line].baseline

    /** Advance of the line without its trailing whitespace. */
    fun getLineMax(line: Int): Float = lines[line].glyphs?.visibleAdvance ?: 0f
    fun getLineWidth(line: Int): Float = lines[line].glyphs?.advance ?: 0f

    fun getLineLeft(line: Int): Float {
        val free = width - getLineMax(line)
        val leftToRight = lines[line].glyphs?.isLeftToRight ?: true
        return when (alignment) {
            Alignment.ALIGN_NORMAL -> if (leftToRight) 0f else free
            Alignment.ALIGN_OPPOSITE -> if (leftToRight) free else 0f
            Alignment.ALIGN_CENTER -> free / 2
        }
    }

    fun getLineRight(line: Int): Float = getLineLeft(line) + getLineMax(line)

    companion object {
        /** Width at which [source] needs no wrapping. */
        @JvmStatic
        fun getDesiredWidth(source: CharSequence, paint: TextPaint): Float {
            if (paint.textSize <= 0f) return 0f
            var start = 0
            return source.toString().split('\n').maxOf { paragraph ->
                val end = start + paragraph.length
                val advance = if (paragraph.isEmpty()) {
                    0f
                } else {
                    TextLayout(styledText(source, start, end, paint).iterator, TextShaping.context(paint)).advance
                }
                start = end + 1
                advance
            }
        }
    }
}

open class StaticLayout private constructor(
    source: CharSequence,
    paint: TextPaint,
    width: Int,
    align: Layout.Alignment,
    spacingmult: Float,
    spacingadd: Float,
    includepad: Boolean,
    bufstart: Int,
    bufend: Int,
    maxLines: Int,
) : Layout(source, paint, width, align, spacingmult, spacingadd, includepad, bufstart, bufend, maxLines) {
    constructor(
        source: CharSequence,
        paint: TextPaint,
        width: Int,
        align: Layout.Alignment,
        spacingmult: Float,
        spacingadd: Float,
        includepad: Boolean,
    ) : this(source, paint, width, align, spacingmult, spacingadd, includepad, 0, source.length, Int.MAX_VALUE)

    constructor(
        source: CharSequence,
        bufstart: Int,
        bufend: Int,
        paint: TextPaint,
        outerwidth: Int,
        align: Layout.Alignment,
        spacingmult: Float,
        spacingadd: Float,
        includepad: Boolean,
    ) : this(source, paint, outerwidth, align, spacingmult, spacingadd, includepad, bufstart, bufend, Int.MAX_VALUE)

    class Builder private constructor(
        private val source: CharSequence,
        private val start: Int,
        private val end: Int,
        private val paint: TextPaint,
        private val width: Int,
    ) {
        private var alignment = Layout.Alignment.ALIGN_NORMAL
        private var spacingMultiplier = 1f
        private var spacingAdd = 0f
        private var includePad = true
        private var maxLines = Int.MAX_VALUE

        fun setAlignment(alignment: Layout.Alignment): Builder = apply { this.alignment = alignment }

        fun setIncludePad(includePad: Boolean): Builder = apply { this.includePad = includePad }

        fun setLineSpacing(spacingAdd: Float, spacingMult: Float): Builder = apply {
            this.spacingAdd = spacingAdd
            this.spacingMultiplier = spacingMult
        }

        // Java picks the break points itself, without hyphenation.
        fun setBreakStrategy(breakStrategy: Int): Builder = this

        fun setHyphenationFrequency(hyphenationFrequency: Int): Builder = this

        fun setMaxLines(maxLines: Int): Builder = apply { this.maxLines = maxLines }

        fun build(): StaticLayout = StaticLayout(
            source,
            paint,
            width,
            alignment,
            spacingMultiplier,
            spacingAdd,
            includePad,
            start,
            end,
            maxLines,
        )

        companion object {
            @JvmStatic
            fun obtain(source: CharSequence, start: Int, end: Int, paint: TextPaint, width: Int): Builder =
                Builder(source, start, end, paint, width)
        }
    }
}
