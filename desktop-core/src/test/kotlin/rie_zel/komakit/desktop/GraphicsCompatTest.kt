package rie_zel.komakit.desktop

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.text.Html
import android.text.Layout
import android.text.Spannable
import android.text.SpannableString
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.style.ForegroundColorSpan
import android.text.style.MetricAffectingSpan
import android.text.style.StyleSpan
import android.text.style.URLSpan
import android.text.util.Linkify
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.TimeUnit

class GraphicsCompatTest {
    private fun textPaint(size: Float = 20f) = TextPaint().apply {
        textSize = size
        color = Color.BLACK
        isAntiAlias = true
    }

    private fun layout(
        text: CharSequence,
        width: Int = 300,
        align: Layout.Alignment = Layout.Alignment.ALIGN_NORMAL,
        mult: Float = 1f,
        paint: TextPaint = textPaint(),
    ) = StaticLayout(text, paint, width, align, mult, 0f, true)

    private fun whiteBitmap(width: Int, height: Int): Bitmap =
        Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { Canvas(it).drawColor(Color.WHITE) }

    /** Bounds of everything that isn't [background], or null when nothing was drawn. */
    private fun ink(bitmap: Bitmap, background: Int = Color.WHITE): Rect? {
        var found: Rect? = null
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                if (bitmap.getPixel(x, y) == background) continue
                val r = found ?: Rect(x, y, x + 1, y + 1).also { found = it }
                r.set(minOf(r.left, x), minOf(r.top, y), maxOf(r.right, x + 1), maxOf(r.bottom, y + 1))
            }
        }
        return found
    }

    private fun drawAt(layout: StaticLayout, x: Float, y: Float, width: Int, height: Int): Bitmap {
        val bitmap = whiteBitmap(width, height)
        Canvas(bitmap).apply {
            save()
            translate(x, y)
            layout.draw(this)
            restore()
        }
        return bitmap
    }

    @Test
    fun `narrower width gives more lines`() {
        val text = "the quick brown fox jumps over the lazy dog and keeps on running"
        val wide = layout(text, width = 1000)
        val narrow = layout(text, width = 100)
        assertEquals(1, wide.getLineCount())
        assertTrue(narrow.getLineCount() > 3)
        assertTrue(narrow.getHeight() > wide.getHeight())
        assertEquals(text.length, narrow.getLineEnd(narrow.getLineCount() - 1))
        for (i in 0 until narrow.getLineCount()) assertTrue(narrow.getLineMax(i) <= 100f)
    }

    @Test
    fun `a long word is broken and newlines split paragraphs`() {
        val broken = layout("a".repeat(100), width = 80)
        assertTrue(broken.getLineCount() > 5)
        for (i in 0 until broken.getLineCount()) assertTrue(broken.getLineMax(i) <= 80f)
        val paragraphs = layout("one\n\ntwo\n")
        assertEquals(4, paragraphs.getLineCount())
        assertEquals(listOf(0, 4, 5, 9), (0..3).map { paragraphs.getLineStart(it) })
    }

    @Test
    fun `empty text is one blank line`() {
        val empty = layout("")
        assertEquals(1, empty.getLineCount())
        assertTrue(empty.getHeight() > 0)
        assertEquals(null, ink(drawAt(empty, 0f, 0f, 300, 50)))
    }

    @Test
    fun `text is drawn inside its box only`() {
        val layout = layout("Hello gjpqy World and then some more words to wrap", width = 150)
        val bitmap = drawAt(layout, 20f, 30f, 250, layout.getHeight() + 60)
        val box = ink(bitmap)!!
        assertTrue(box.left >= 19 && box.right <= 171, "$box")
        assertTrue(box.top >= 30 && box.bottom <= 30 + layout.getHeight(), "$box")
        assertTrue(box.height() > layout.getHeight() / 2)
    }

    @Test
    fun `alignment moves the line`() {
        val boxes = Layout.Alignment.entries.associateWith {
            ink(drawAt(layout("mid", width = 300, align = it), 0f, 0f, 300, 40))!!
        }
        val normal = boxes.getValue(Layout.Alignment.ALIGN_NORMAL)
        val centre = boxes.getValue(Layout.Alignment.ALIGN_CENTER)
        val opposite = boxes.getValue(Layout.Alignment.ALIGN_OPPOSITE)
        assertTrue(normal.left < 5)
        assertTrue(opposite.right > 295)
        assertEquals(150.0, centre.exactCenterX().toDouble(), 3.0)
    }

    @Test
    fun `spacing raises the height of every line but the last`() {
        val text = "one\ntwo\nthree"
        val plain = layout(text).getHeight()
        assertTrue(layout(text, mult = 1.5f).getHeight() > plain)
        assertEquals(layout("one").getHeight(), layout("one", mult = 1.5f).getHeight())
        val built = StaticLayout.Builder.obtain(text, 0, text.length, textPaint(), 300)
            .setLineSpacing(10f, 1f)
            .setIncludePad(true)
            .setBreakStrategy(1)
            .setHyphenationFrequency(1)
            .build()
        assertEquals(plain + 20, built.getHeight())
    }

    @Test
    fun `spans change color, weight and size`() {
        val text = SpannableString("plain colored")
        text.setSpan(ForegroundColorSpan(Color.RED), 6, 13, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        val bitmap = drawAt(layout(text), 0f, 0f, 300, 40)
        var red = 0
        for (y in 0 until 40) for (x in 0 until 300) if (bitmap.getPixel(x, y) == Color.RED) red++
        assertTrue(red > 0)

        val bold = SpannableString("weighty words").apply { setSpan(StyleSpan(Typeface.BOLD), 0, length, 0) }
        assertTrue(Layout.getDesiredWidth(bold, textPaint()) > Layout.getDesiredWidth("weighty words", textPaint()))

        // Extensions ship their own font spans.
        val big = object : MetricAffectingSpan() {
            override fun updateDrawState(tp: TextPaint) {
                tp.textSize = 40f
            }

            override fun updateMeasureState(textPaint: TextPaint) = updateDrawState(textPaint)
        }
        val sized = SpannableString("tall").apply { setSpan(big, 0, length, Spanned.SPAN_INCLUSIVE_INCLUSIVE) }
        assertTrue(layout(sized).getHeight() > layout("tall").getHeight())
    }

    @Test
    fun `fromHtml keeps breaks, styles and entities`() {
        val html = Html.fromHtml(
            "<p>one<br> two &amp; &lt;x&gt;</p>\n<p><b>bold</b>   <i>it</i></p>",
            Html.FROM_HTML_MODE_LEGACY,
        )
        assertEquals("one\ntwo & <x>\n\nbold it\n\n", html.toString())
        val styles = html.getSpans(0, html.length, StyleSpan::class.java)
        assertEquals(listOf(Typeface.BOLD, Typeface.ITALIC), styles.map { it.getStyle() })
        assertEquals("bold", html.subSequence(html.getSpanStart(styles[0]), html.getSpanEnd(styles[0])).toString())
        assertEquals("a\nb\n", Html.fromHtml("<p>a</p><p>b</p>", Html.FROM_HTML_MODE_COMPACT).toString())
        assertEquals("&lt;a&gt; &amp; &#233;", Html.escapeHtml("<a> & é"))
    }

    @Test
    fun `builder edits move spans`() {
        val builder = SpannableStringBuilder("hello world")
        val span = StyleSpan(Typeface.BOLD)
        builder.setSpan(span, 6, 11, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        builder.insert(0, ">> ")
        assertEquals(9 to 14, builder.getSpanStart(span) to builder.getSpanEnd(span))
        builder.append("!")
        assertEquals(14, builder.getSpanEnd(span))
        builder.delete(9, 14)
        assertEquals(">> hello !", builder.toString())
        assertEquals(-1, builder.getSpanStart(span))
    }

    @Test
    fun `linkify marks web and mail addresses`() {
        val text: Spannable = SpannableString("see https://example.org/a. or www.test.com, mail me@host.net")
        assertTrue(Linkify.addLinks(text, Linkify.ALL))
        val urls = text.getSpans(0, text.length, URLSpan::class.java).map { it.getURL() }
        assertEquals(setOf("https://example.org/a", "http://www.test.com", "mailto:me@host.net"), urls.toSet())
    }

    @Test
    fun `canvas transforms and clips are restored`() {
        val bitmap = whiteBitmap(100, 100)
        val paint = Paint().apply { color = Color.BLACK }
        val canvas = Canvas(bitmap)
        val count = canvas.save()
        canvas.translate(50f, 50f)
        canvas.clipRect(0, 0, 10, 10)
        canvas.drawRect(-50f, -50f, 50f, 50f, paint)
        assertEquals(Rect(50, 50, 60, 60), ink(bitmap))
        canvas.restoreToCount(count)
        canvas.drawRect(0f, 0f, 5f, 5f, paint)
        assertEquals(Rect(0, 0, 60, 60), ink(bitmap))
        canvas.save()
        canvas.scale(2f, 2f)
        canvas.drawRect(40f, 40f, 45f, 45f, paint)
        canvas.restore()
        assertEquals(Rect(0, 0, 90, 90), ink(bitmap))
    }

    @Test
    fun `pixel buffers round trip and eraseColor replaces`() {
        // Premultiplied RGBA: opaque red, half transparent green, clear.
        val pixels = byteArrayOf(-1, 0, 0, -1, 0, -128, 0, -128, 0, 0, 0, 0)
        val bitmap = Bitmap.createBitmap(3, 1, Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
        assertEquals(Color.RED, bitmap.getPixel(0, 0))
        assertEquals(Color.argb(128, 0, 255, 0), bitmap.getPixel(1, 0))
        val out = ByteBuffer.allocate(12)
        bitmap.copyPixelsToBuffer(out)
        assertArrayEquals(pixels, out.array())
        bitmap.eraseColor(Color.argb(10, 0, 0, 255))
        assertEquals(10, Color.alpha(bitmap.getPixel(0, 0)))
        bitmap.eraseColor(Color.TRANSPARENT)
        assertEquals(0, bitmap.getPixel(0, 0))
    }

    /** The drawing steps of the extensions' text interceptor. */
    @Test
    fun `an author note renders to a readable png`() {
        val width = 600
        val heading = layout("Author's note", 560, paint = textPaint(36f).apply { typeface(Typeface.DEFAULT_BOLD) })
        val body = layout(
            Html.fromHtml(
                "<p>Thanks for reading! This <b>bold</b> and <i>italic</i> paragraph is long enough to wrap " +
                    "over several lines of the picture, with <u>underlined</u> and <s>struck</s> words, " +
                    "<font color=\"#c02020\">red text</font>, x<sup>2</sup> and H<sub>2</sub>O.</p>" +
                    "<p>Second paragraph &mdash; &quot;quoted&quot; &amp; escaped.</p>" +
                    "<p>日本語のテキストと中文文本以及한국어。これは折り返しを確認するための長い行です。</p>" +
                    "<p>Emoji: 😀 ❤ ★ ☺</p>",
                Html.FROM_HTML_MODE_LEGACY,
            ),
            560,
            mult = 1.1f,
            paint = textPaint(26f),
        )
        val centred = layout("See you next week", 560, Layout.Alignment.ALIGN_CENTER, paint = textPaint(24f))
        val height = 20 + heading.getHeight() + 16 + body.getHeight() + centred.getHeight() + 20
        val bitmap = whiteBitmap(width, height)
        val canvas = Canvas(bitmap)
        var y = 20f
        for ((part, gap) in listOf(heading to 16, body to 0, centred to 0)) {
            canvas.save()
            canvas.translate(20f, y)
            part.draw(canvas)
            canvas.restore()
            y += part.getHeight() + gap
        }
        val png = ByteArrayOutputStream()
        assertTrue(bitmap.compress(Bitmap.CompressFormat.PNG, 100, png))
        System.getenv("KOMAKIT_SAMPLE_PNG")?.let { File(it).writeBytes(png.toByteArray()) }
        val decoded = BitmapFactory.decodeByteArray(png.toByteArray(), 0, png.size())!!
        assertEquals(width, decoded.width)
        val box = ink(decoded)!!
        assertTrue(box.left >= 19 && box.right <= 581 && box.top >= 20 && box.bottom <= height - 20, "$box")
    }

    @Test
    fun `tiles at fractional positions leave no seam`() {
        val tile = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.BLACK) }
        val bitmap = whiteBitmap(10, 4)
        val canvas = Canvas(bitmap)
        val third = 9.9999f / 3
        for (i in 0 until 3) canvas.drawBitmap(tile, null, RectF(i * third, 0f, (i + 1) * third, 3.9999f), null)
        for (x in 0 until 10) for (y in 0 until 4) assertEquals(Color.BLACK, bitmap.getPixel(x, y), "$x,$y")

        fun at(left: Float, top: Float) = whiteBitmap(10, 10).also { Canvas(it).drawBitmap(tile, left, top, null) }
        assertEquals(Rect(5, 2, 9, 6), ink(at(4.6f, 2.4f)))
        assertEquals(Rect(0, 0, 3, 4), ink(at(-0.6f, -0.4f)))
    }

    @Test
    fun `transparent pixels are black in a jpeg`() {
        val bitmap = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)
        fun jpegRed(): Double {
            val jpeg = ByteArrayOutputStream()
            assertTrue(bitmap.compress(Bitmap.CompressFormat.JPEG, 90, jpeg))
            return Color.red(BitmapFactory.decodeByteArray(jpeg.toByteArray(), 0, jpeg.size())!!.getPixel(8, 8)).toDouble()
        }
        assertEquals(0.0, jpegRed(), 2.0)
        bitmap.eraseColor(Color.argb(128, 255, 255, 255))
        assertEquals(128.0, jpegRed(), 2.0)
        bitmap.eraseColor(Color.WHITE)
        assertEquals(255.0, jpegRed(), 2.0)
    }

    @Test
    fun `a crop outside the bitmap is an illegal argument`() {
        val bitmap = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)
        fun crop(x: Int, y: Int, width: Int, height: Int) = Bitmap.createBitmap(bitmap, x, y, width, height)
        val outside = listOf<() -> Bitmap>(
            { crop(2, 0, 4, 4) },
            { crop(0, 2, 4, 4) },
            { crop(-1, 0, 2, 2) },
            { crop(0, -1, 2, 2) },
            { crop(0, 0, 0, 2) },
            { crop(1, 0, Int.MAX_VALUE, 2) },
        )
        for (block in outside) assertThrows(IllegalArgumentException::class.java) { block() }
        assertEquals(2, crop(2, 2, 2, 2).width)
    }

    @Test
    fun `maxLines ends the last line where the next would start`() {
        val text = "aaaa bbbb cccc dddd"
        val all = layout(text, width = 50)
        assertTrue(all.getLineCount() > 2)
        fun limited(maxLines: Int, source: String = text) =
            StaticLayout.Builder.obtain(source, 0, source.length, textPaint(), 50).setMaxLines(maxLines).build()
        for (maxLines in 1 until all.getLineCount()) {
            val cut = limited(maxLines)
            assertEquals(maxLines, cut.getLineCount())
            assertEquals(all.getLineEnd(maxLines - 1), cut.getLineEnd(maxLines - 1))
        }
        assertEquals(text.length, limited(100).getLineEnd(all.getLineCount() - 1))
        assertEquals(2, limited(1, "a\nb\nc").getLineEnd(0))
    }

    @Test
    fun `text is measured without a reachable display`() {
        val java = File(System.getProperty("java.home"), "bin/java").path
        val process = ProcessBuilder(java, "-cp", System.getProperty("java.class.path"), HeadlessProbe::class.java.name)
            .redirectErrorStream(true)
            .apply { environment()["DISPLAY"] = ":987" }
            .start()
        val output = process.inputStream.bufferedReader().readText()
        assertTrue(process.waitFor(1, TimeUnit.MINUTES))
        assertEquals(0, process.exitValue(), output)
        assertTrue("measured" in output, output)
    }

    /** Starts like the app does, then measures text. */
    object HeadlessProbe {
        @JvmStatic
        fun main(args: Array<String>) {
            rie_zel.komakit.desktop.main(args)
            check(TextPaint().apply { textSize = 20f }.measureText("text") > 0f)
            println("measured")
        }
    }

    private fun TextPaint.typeface(typeface: Typeface) {
        setTypeface(typeface)
    }

    private companion object {
        init {
            System.setProperty("java.awt.headless", "true")
        }
    }
}
