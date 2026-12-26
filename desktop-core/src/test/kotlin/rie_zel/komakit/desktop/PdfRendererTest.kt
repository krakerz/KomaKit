package rie_zel.komakit.desktop

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Rect
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import org.apache.pdfbox.pdmodel.PDDocument
import org.apache.pdfbox.pdmodel.PDPage
import org.apache.pdfbox.pdmodel.PDPageContentStream
import org.apache.pdfbox.pdmodel.common.PDRectangle
import org.apache.pdfbox.pdmodel.encryption.AccessPermission
import org.apache.pdfbox.pdmodel.encryption.StandardProtectionPolicy
import org.apache.pdfbox.pdmodel.graphics.blend.BlendMode
import org.apache.pdfbox.pdmodel.graphics.image.LosslessFactory
import org.apache.pdfbox.pdmodel.graphics.state.PDExtendedGraphicsState
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.PrintStream
import java.nio.file.Files
import kotlin.random.Random
import java.awt.Color as AwtColor

class PdfRendererTest {
    @TempDir
    lateinit var dir: File

    private val background = 0xFF336699.toInt()

    private fun pdf(build: PDDocument.() -> Unit): File = File.createTempFile("test", ".pdf", dir).also { file ->
        PDDocument().use {
            it.build()
            it.save(file)
        }
    }

    private fun PDDocument.page(width: Float, height: Float, rotation: Int = 0, draw: PDPageContentStream.() -> Unit = {}) {
        val page = PDPage(PDRectangle(width, height))
        page.rotation = rotation
        addPage(page)
        PDPageContentStream(this, page).use { it.draw() }
    }

    /** 30 x 40 points, 10 from the left and 20 from the bottom. */
    private fun PDPageContentStream.redBox() {
        setNonStrokingColor(AwtColor.RED)
        addRect(10f, 20f, 30f, 40f)
        fill()
    }

    private fun boxPdf(rotation: Int = 0) = pdf { page(100f, 200f, rotation) { redBox() } }

    private fun open(file: File) = PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY))

    private fun bitmap(width: Int, height: Int): Bitmap =
        Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { it.eraseColor(background) }

    private fun render(
        file: File,
        bitmap: Bitmap,
        clip: Rect? = null,
        matrix: Matrix? = null,
        mode: Int = PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY,
    ): Bitmap {
        open(file).use { renderer -> renderer.openPage(0).use { it.render(bitmap, clip, matrix, mode) } }
        return bitmap
    }

    private fun assertOnly(box: Rect, color: Int, bitmap: Bitmap) {
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                val expected = if (box.contains(x, y)) color else background
                if (bitmap.getPixel(x, y) != expected) {
                    assertEquals(Integer.toHexString(expected), Integer.toHexString(bitmap.getPixel(x, y)), "pixel $x, $y")
                }
            }
        }
    }

    @Test
    fun `page count and size`() {
        val file = pdf {
            page(100.9f, 200f)
            page(100f, 200f, rotation = 90)
            page(100f, 200f, rotation = 180)
        }
        open(file).use { renderer ->
            assertEquals(3, renderer.getPageCount())
            val sizes = (0 until 3).map { i ->
                renderer.openPage(i).use { Triple(it.getIndex(), it.getWidth(), it.getHeight()) }
            }
            assertEquals(listOf(Triple(0, 100, 200), Triple(1, 200, 100), Triple(2, 100, 200)), sizes)
        }
    }

    @Test
    fun `draws over what the bitmap holds`() {
        assertOnly(Rect(10, 140, 40, 180), Color.RED, render(boxPdf(), bitmap(100, 200)))
        val print = render(boxPdf(), bitmap(100, 200), mode = PdfRenderer.Page.RENDER_MODE_FOR_PRINT)
        assertOnly(Rect(10, 140, 40, 180), Color.RED, print)
    }

    @Test
    fun `a rotated page is drawn upright`() {
        // Turned clockwise, the bottom left corner becomes the top left one.
        assertOnly(Rect(20, 10, 60, 40), Color.RED, render(boxPdf(rotation = 90), bitmap(200, 100)))
    }

    @Test
    fun `fills a bitmap with other proportions`() {
        assertOnly(Rect(30, 140, 120, 180), Color.RED, render(boxPdf(), bitmap(300, 200)))
        assertOnly(Rect(10, 280, 40, 360), Color.RED, render(boxPdf(), bitmap(100, 400)))
    }

    @Test
    fun `scales the page into the clip`() {
        val clip = Rect(50, 100, 250, 300)
        assertOnly(Rect(70, 240, 130, 280), Color.RED, render(boxPdf(), bitmap(300, 400), clip))
        assertOnly(Rect(0, 0, 0, 0), Color.RED, render(boxPdf(), bitmap(300, 400), Rect(5, 5, 5, 5)))
    }

    @Test
    fun `nothing gets past the clip`() {
        val oversized = pdf {
            page(100f, 200f) {
                setNonStrokingColor(AwtColor.RED)
                addRect(-500f, -500f, 2000f, 2000f)
                fill()
            }
        }
        val clip = Rect(50, 100, 150, 300)
        assertOnly(clip, Color.RED, render(oversized, bitmap(300, 400), clip))
        val enlarged = Matrix().apply { setScale(10f, 10f) }
        assertOnly(clip, Color.RED, render(oversized, bitmap(300, 400), clip, enlarged))
    }

    @Test
    fun `a matrix places the page on the bitmap`() {
        val matrix = Matrix().apply {
            setScale(2f, 1f)
            postTranslate(50f, 30f)
        }
        assertOnly(Rect(70, 170, 130, 210), Color.RED, render(boxPdf(), bitmap(300, 300), matrix = matrix))
        // The clip cuts and does not move the page.
        val cut = render(boxPdf(), bitmap(300, 300), Rect(100, 180, 300, 300), matrix)
        assertOnly(Rect(100, 180, 130, 210), Color.RED, cut)
    }

    @Test
    fun `blend modes see the bitmap`() {
        val file = pdf {
            page(100f, 200f) {
                setGraphicsStateParameters(PDExtendedGraphicsState().apply { blendMode = BlendMode.MULTIPLY })
                redBox()
            }
        }
        assertOnly(Rect(10, 140, 40, 180), 0xFF330000.toInt(), render(file, bitmap(100, 200)))
    }

    @Test
    fun `reads a file larger than one block`() {
        val noise = BufferedImage(120, 90, BufferedImage.TYPE_INT_RGB)
        val random = Random(1)
        for (y in 0 until 90) for (x in 0 until 120) noise.setRGB(x, y, random.nextInt())
        val file = pdf {
            val image = LosslessFactory.createFromImage(this, noise)
            repeat(3) { page(120f, 90f) { drawImage(image, 0f, 0f, 120f, 90f) } }
        }
        assertTrue(file.length() > 30_000)
        val expected = noise.getRGB(0, 0, 120, 90, null, 0, 120)
        open(file).use { renderer ->
            for (i in 2 downTo 0) {
                val target = bitmap(120, 90)
                renderer.openPage(i).use { it.render(target, null, null, 1) }
                assertArrayEquals(expected, IntArray(120 * 90).also { target.getPixels(it, 0, 120, 0, 0, 120, 90) })
            }
        }
    }

    @Test
    fun `broken and protected files`() {
        val broken = File(dir, "broken.pdf").apply { writeText("this is no PDF ".repeat(1000)) }
        val empty = File(dir, "empty.pdf").apply { createNewFile() }
        val locked = pdf {
            page(100f, 200f)
            protect(StandardProtectionPolicy("owner", "user", AccessPermission()))
        }
        assertThrows(IOException::class.java) { open(broken) }
        assertThrows(IOException::class.java) { open(empty) }
        assertThrows(SecurityException::class.java) { open(locked) }
        for (file in listOf(broken, empty, locked)) assertReleased(file)
        assertThrows(IllegalArgumentException::class.java) { PdfRenderer(ParcelFileDescriptor.createPipe()[0]) }
    }

    @Test
    fun `wrong order of calls`() {
        val file = pdf { repeat(2) { page(100f, 200f) } }
        val renderer = open(file)
        val page = renderer.openPage(0)
        assertThrows(IllegalStateException::class.java) { renderer.openPage(1) }
        assertThrows(IllegalStateException::class.java) { renderer.close() }
        page.close()
        assertThrows(IllegalStateException::class.java) { page.render(bitmap(10, 10), null, null, 1) }
        assertThrows(IllegalStateException::class.java) { page.close() }

        val second = renderer.openPage(1)
        assertThrows(IllegalStateException::class.java) { page.close() }
        second.close()
        renderer.close()
        assertThrows(IllegalStateException::class.java) { renderer.getPageCount() }
        assertThrows(IllegalStateException::class.java) { renderer.openPage(0) }
        assertThrows(IllegalStateException::class.java) { renderer.close() }
    }

    @Test
    fun `wrong arguments`() {
        open(boxPdf()).use { renderer ->
            for (index in listOf(-1, 1)) {
                assertThrows(IllegalArgumentException::class.java) { renderer.openPage(index) }
            }
            renderer.openPage(0).use { page ->
                val rgb = Bitmap.createBitmap(100, 200, Bitmap.Config.RGB_565)
                assertThrows(IllegalArgumentException::class.java) { page.render(rgb, null, null, 1) }
                val target = bitmap(100, 200)
                for (clip in listOf(Rect(-1, 0, 50, 50), Rect(0, -1, 50, 50), Rect(0, 0, 101, 50), Rect(0, 0, 50, 201))) {
                    assertThrows(IllegalArgumentException::class.java) { page.render(target, clip, null, 1) }
                }
                for (mode in listOf(0, 3)) {
                    assertThrows(IllegalArgumentException::class.java) { page.render(target, null, null, mode) }
                }
                assertOnly(Rect(0, 0, 0, 0), Color.RED, target)
            }
        }
    }

    @Test
    fun `writes nothing to stdout`() {
        val file = boxPdf()
        val broken = File(dir, "broken.pdf").apply { writeText("%PDF-1.4\nnothing") }
        val previous = System.out
        val captured = ByteArrayOutputStream()
        System.setOut(PrintStream(captured, true))
        try {
            render(file, bitmap(100, 200))
            assertThrows(IOException::class.java) { open(broken) }
        } finally {
            System.setOut(previous)
        }
        assertEquals("", captured.toString())
    }

    @Test
    fun `the file can be deleted after closing`() {
        val file = boxPdf()
        render(file, bitmap(100, 200))
        assertReleased(file)
        assertTrue(file.delete())
        assertFalse(file.exists())
    }

    /** Linux deletes open files too, so look for a handle that is still open. */
    private fun assertReleased(file: File) {
        val open = File("/proc/self/fd").listFiles().orEmpty().mapNotNull { fd ->
            runCatching { Files.readSymbolicLink(fd.toPath()).toString() }.getOrNull()
        }
        assertFalse(file.canonicalPath in open, "still open: ${file.name}")
    }
}
