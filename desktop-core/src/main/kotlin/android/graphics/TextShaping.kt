package android.graphics

import android.text.TextPaint
import java.awt.Font
import java.awt.GraphicsEnvironment
import java.awt.font.FontRenderContext
import java.awt.font.LineMetrics
import java.awt.font.TextAttribute
import java.awt.font.TextLayout
import java.awt.geom.AffineTransform
import java.text.AttributedString
import java.util.concurrent.ConcurrentHashMap

/** Text measuring and shaping shared by Paint, Canvas and android.text. */
internal object TextShaping {
    private val antiAliased = FontRenderContext(null, true, true)
    private val aliased = FontRenderContext(null, false, true)

    /** Physical fonts found for code points no logical font covers. */
    private val fallbacks = ConcurrentHashMap<Int, List<Font>>()

    private val installed: List<Font> by lazy {
        // Java renders color emoji fonts as blanks, so they never count as covering a character.
        GraphicsEnvironment.getLocalGraphicsEnvironment().allFonts.filterNot { "Color" in it.fontName }
    }

    fun context(paint: Paint): FontRenderContext = if (paint.isAntiAlias) antiAliased else aliased

    fun font(paint: Paint): Font {
        val typeface = paint.getTypeface() ?: Typeface.DEFAULT
        return styled(typeface.font, typeface.style, paint)
    }

    private fun styled(base: Font, style: Int, paint: Paint): Font {
        val bold = if (paint.isFakeBoldText) Font.BOLD else 0
        val font = base.deriveFont(style or bold, paint.textSize.coerceAtLeast(0f))
        // A translating font transform would carry its offset into the following runs, so use Java's super/subscript.
        val shift = (paint as? TextPaint)?.baselineShift ?: 0
        val placed = if (shift == 0) {
            font
        } else {
            val side = if (shift < 0) TextAttribute.SUPERSCRIPT_SUPER else TextAttribute.SUPERSCRIPT_SUB
            font.deriveFont(mapOf(TextAttribute.SUPERSCRIPT to side))
        }
        if (paint.textScaleX == 1f && paint.textSkewX == 0f) return placed
        val transform = AffineTransform(paint.textScaleX.toDouble(), 0.0, paint.textSkewX.toDouble(), 1.0, 0.0, 0.0)
        return placed.deriveFont(transform)
    }

    private fun fontFor(codePoint: Int, primary: Font, paint: Paint): Font? {
        if (primary.canDisplay(codePoint)) return primary
        val style = (paint.getTypeface() ?: Typeface.DEFAULT).style
        val logical = styled(Typeface.DEFAULT.font, style, paint)
        if (logical.canDisplay(codePoint)) return logical
        val found = fallbacks.computeIfAbsent(codePoint) { listOfNotNull(installed.firstOrNull { f -> f.canDisplay(it) }) }
        return found.firstOrNull()?.let { styled(it, style, paint) }
    }

    fun canDisplay(text: String, paint: Paint): Boolean {
        val primary = font(paint)
        return text.codePoints().allMatch { fontFor(it, primary, paint) != null }
    }

    /** Sets the fonts and decorations of [paint] on `start until end` of [string], whose plain text is [text]. */
    fun style(string: AttributedString, text: String, start: Int, end: Int, paint: Paint) {
        if (start >= end) return
        paint.textAttributes().forEach { (key, value) -> string.addAttribute(key, value, start, end) }
        val primary = font(paint)
        var runStart = start
        var runFont = primary
        var i = start
        while (i < end) {
            val codePoint = text.codePointAt(i)
            val font = fontFor(codePoint, primary, paint) ?: primary
            if (font != runFont) {
                if (i > runStart) string.addAttribute(TextAttribute.FONT, runFont, runStart, i)
                runStart = i
                runFont = font
            }
            i += Character.charCount(codePoint)
        }
        string.addAttribute(TextAttribute.FONT, runFont, runStart, end)
    }

    /** Line breaks and tabs have no glyphs; one space each keeps the offsets. */
    fun printable(text: String): String = text.replace('\n', ' ').replace('\r', ' ').replace('\t', ' ')

    fun layout(text: String, paint: Paint): TextLayout? {
        if (text.isEmpty() || paint.textSize <= 0f) return null
        val plain = printable(text)
        val string = AttributedString(plain)
        style(string, plain, 0, plain.length, paint)
        return TextLayout(string.iterator, context(paint))
    }

    fun advance(text: String, paint: Paint): Float = layout(text, paint)?.advance ?: 0f

    fun lineMetrics(paint: Paint): LineMetrics = font(paint).getLineMetrics("Hg", context(paint))
}
