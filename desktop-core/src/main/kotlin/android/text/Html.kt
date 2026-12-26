@file:Suppress("unused")

package android.text

import android.graphics.Color
import android.graphics.Typeface
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.SubscriptSpan
import android.text.style.SuperscriptSpan
import android.text.style.TypefaceSpan
import android.text.style.URLSpan
import android.text.style.UnderlineSpan
import org.jsoup.Jsoup
import org.jsoup.nodes.Element
import org.jsoup.nodes.Node
import org.jsoup.nodes.TextNode

/** The tags android.text.Html knows, without images, bullets and quote margins. */
object Html {
    const val FROM_HTML_MODE_LEGACY = 0
    const val FROM_HTML_MODE_COMPACT = 63
    const val FROM_HTML_SEPARATOR_LINE_BREAK_PARAGRAPH = 1
    const val FROM_HTML_SEPARATOR_LINE_BREAK_HEADING = 2
    const val FROM_HTML_SEPARATOR_LINE_BREAK_LIST_ITEM = 4
    const val FROM_HTML_SEPARATOR_LINE_BREAK_LIST = 8
    const val FROM_HTML_SEPARATOR_LINE_BREAK_DIV = 16
    const val FROM_HTML_SEPARATOR_LINE_BREAK_BLOCKQUOTE = 32

    private val headingSizes = floatArrayOf(1.5f, 1.4f, 1.3f, 1.2f, 1.1f, 1f)

    @JvmStatic
    fun fromHtml(source: String): Spanned = fromHtml(source, FROM_HTML_MODE_LEGACY)

    @JvmStatic
    fun fromHtml(source: String, flags: Int): Spanned {
        val out = SpannableStringBuilder()
        Jsoup.parseBodyFragment(source).body().childNodes().forEach { convert(it, out, flags) }
        return out
    }

    @JvmStatic
    fun escapeHtml(text: CharSequence): String = buildString {
        var i = 0
        while (i < text.length) {
            val codePoint = Character.codePointAt(text, i)
            when {
                codePoint == '<'.code -> append("&lt;")
                codePoint == '>'.code -> append("&gt;")
                codePoint == '&'.code -> append("&amp;")
                codePoint == ' '.code && i + 1 < text.length && text[i + 1] == ' ' -> append("&nbsp;")
                codePoint > 0x7E || codePoint < ' '.code -> append("&#").append(codePoint).append(';')
                else -> appendCodePoint(codePoint)
            }
            i += Character.charCount(codePoint)
        }
    }

    private fun convert(node: Node, out: SpannableStringBuilder, flags: Int) {
        if (node is TextNode) {
            appendText(node.wholeText, out)
            return
        }
        if (node !is Element) return
        val tag = node.normalName()
        if (tag == "br") {
            out.append('\n')
            return
        }
        val breaks = blockBreaks(tag, flags)
        if (breaks > 0) breakLines(out, breaks)
        val start = out.length
        node.childNodes().forEach { convert(it, out, flags) }
        if (out.length > start) {
            spansFor(node, tag).forEach { out.setSpan(it, start, out.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
        }
        if (breaks > 0) breakLines(out, breaks)
    }

    private fun blockBreaks(tag: String, flags: Int): Int {
        val flag = when (tag) {
            "p" -> FROM_HTML_SEPARATOR_LINE_BREAK_PARAGRAPH
            "h1", "h2", "h3", "h4", "h5", "h6" -> FROM_HTML_SEPARATOR_LINE_BREAK_HEADING
            "li" -> FROM_HTML_SEPARATOR_LINE_BREAK_LIST_ITEM
            "ul", "ol" -> FROM_HTML_SEPARATOR_LINE_BREAK_LIST
            "div" -> FROM_HTML_SEPARATOR_LINE_BREAK_DIV
            "blockquote" -> FROM_HTML_SEPARATOR_LINE_BREAK_BLOCKQUOTE
            else -> return 0
        }
        return if (flags and flag != 0) 1 else 2
    }

    private fun breakLines(out: SpannableStringBuilder, count: Int) {
        if (out.isEmpty()) return
        var present = 0
        while (present < out.length && out[out.length - 1 - present] == '\n') present++
        repeat(count - present) { out.append('\n') }
    }

    /** Collapses whitespace runs to one space and drops them at the start of a line. */
    private fun appendText(text: String, out: SpannableStringBuilder) {
        val collapsed = StringBuilder()
        for (c in text) {
            if (c == ' ' || c == '\n' || c == '\r' || c == '\t') {
                val previous = if (collapsed.isNotEmpty()) collapsed.last() else out.lastOrNull() ?: '\n'
                if (previous != ' ' && previous != '\n') collapsed.append(' ')
            } else {
                collapsed.append(c)
            }
        }
        out.append(collapsed)
    }

    private fun spansFor(element: Element, tag: String): List<Any> = buildList {
        when (tag) {
            "b", "strong" -> add(StyleSpan(Typeface.BOLD))
            "i", "em", "cite", "dfn" -> add(StyleSpan(Typeface.ITALIC))
            "u" -> add(UnderlineSpan())
            "s", "strike", "del" -> add(StrikethroughSpan())
            "big" -> add(RelativeSizeSpan(1.25f))
            "small" -> add(RelativeSizeSpan(0.8f))
            "sup" -> add(SuperscriptSpan())
            "sub" -> add(SubscriptSpan())
            "tt" -> add(TypefaceSpan("monospace"))
            "a" -> if (element.hasAttr("href")) add(URLSpan(element.attr("href")))
            "font" -> {
                color(element.attr("color"))?.let { add(ForegroundColorSpan(it)) }
                if (element.hasAttr("face")) add(TypefaceSpan(element.attr("face")))
            }
            "h1", "h2", "h3", "h4", "h5", "h6" -> {
                add(RelativeSizeSpan(headingSizes[tag[1] - '1']))
                add(StyleSpan(Typeface.BOLD))
            }
        }
        element.attr("style").split(';').forEach { declaration ->
            val name = declaration.substringBefore(':').trim().lowercase()
            val value = declaration.substringAfter(':', "").trim()
            when (name) {
                "color" -> color(value)?.let { add(ForegroundColorSpan(it)) }
                "background", "background-color" -> color(value)?.let { add(BackgroundColorSpan(it)) }
                "text-decoration" -> if ("line-through" in value) add(StrikethroughSpan())
            }
        }
    }

    private fun color(value: String): Int? =
        if (value.isEmpty()) null else runCatching { Color.parseColor(value) }.getOrNull()
}
