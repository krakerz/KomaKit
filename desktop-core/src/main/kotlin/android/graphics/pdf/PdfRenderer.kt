@file:Suppress("unused")

package android.graphics.pdf

import android.graphics.Bitmap
import android.graphics.Matrix
import android.graphics.Rect
import android.os.ParcelFileDescriptor
import org.apache.pdfbox.Loader
import org.apache.pdfbox.pdmodel.PDDocument
import org.apache.pdfbox.pdmodel.encryption.InvalidPasswordException
import org.apache.pdfbox.rendering.PDFRenderer
import org.apache.pdfbox.rendering.PageDrawer
import org.apache.pdfbox.rendering.PageDrawerParameters
import org.apache.pdfbox.rendering.RenderDestination
import java.awt.Graphics2D
import java.awt.Rectangle
import java.awt.geom.AffineTransform
import java.io.FileInputStream
import java.io.IOException
import java.util.logging.Level
import java.util.logging.Logger

/** android.graphics.pdf.PdfRenderer on PDFBox. Owns [input] and closes it. */
class PdfRenderer(private val input: ParcelFileDescriptor) : AutoCloseable {
    private val stream = input.openInputStream() as? FileInputStream
        ?: throw IllegalArgumentException("file descriptor not seekable")
    private val document: PDDocument
    private val pageCount: Int
    private var closed = false
    private var openPage: Page? = null

    init {
        try {
            document = Loader.loadPDF(ChannelRead(stream.channel))
            pageCount = document.numberOfPages
        } catch (e: Exception) {
            closeInput()
            throw when (e) {
                is InvalidPasswordException -> SecurityException("password required or incorrect password", e)
                is IOException -> e
                else -> IOException("file not in PDF format or corrupted", e)
            }
        }
    }

    fun getPageCount(): Int {
        checkOpen()
        return pageCount
    }

    fun openPage(index: Int): Page {
        checkOpen()
        checkNoPage()
        require(index in 0 until pageCount) { "Invalid page index" }
        return Page(this, index).also { openPage = it }
    }

    override fun close() {
        checkOpen()
        checkNoPage()
        closed = true
        try {
            document.close()
        } catch (_: IOException) {
            // Nothing was written, so nothing is lost.
        } finally {
            closeInput()
        }
    }

    private fun closeInput() {
        runCatching { stream.close() }
        input.close()
    }

    private fun checkOpen() = check(!closed) { "Already closed" }

    private fun checkNoPage() = check(openPage == null) { "Current page not closed" }

    class Page internal constructor(private val renderer: PdfRenderer, private val index: Int) : AutoCloseable {
        private val pointWidth: Float
        private val pointHeight: Float

        init {
            val page = renderer.document.getPage(index)
            val box = page.cropBox
            val sideways = page.rotation % 180 != 0
            pointWidth = if (sideways) box.height else box.width
            pointHeight = if (sideways) box.width else box.height
        }

        fun getIndex(): Int = index
        fun getWidth(): Int = pointWidth.toInt()
        fun getHeight(): Int = pointHeight.toInt()

        /** [transform] goes from page points to pixels of the whole [destination], also with a [destClip]. */
        fun render(destination: Bitmap, destClip: Rect?, transform: Matrix?, renderMode: Int) {
            checkOpen()
            require(destination.config == Bitmap.Config.ARGB_8888) { "Unsupported pixel format" }
            val target = when (renderMode) {
                RENDER_MODE_FOR_DISPLAY -> RenderDestination.VIEW
                RENDER_MODE_FOR_PRINT -> RenderDestination.PRINT
                else -> throw IllegalArgumentException("Unsupported render mode")
            }
            val clip = destClip ?: Rect(0, 0, destination.width, destination.height)
            require(
                clip.left >= 0 && clip.top >= 0 && clip.right <= destination.width && clip.bottom <= destination.height,
            ) { "destBounds not in destination" }
            if (clip.isEmpty()) return

            val toPixels = transform?.toAffineTransform()?.apply {
                preConcatenate(AffineTransform.getTranslateInstance(-clip.left.toDouble(), -clip.top.toDouble()))
            } ?: AffineTransform.getScaleInstance(
                clip.width() / pointWidth.toDouble(),
                clip.height() / pointHeight.toDouble(),
            )
            // Shares the bitmap's pixels. PDFBox replaces the clip of the graphics, so only the image's edge holds.
            val area = destination.image.getSubimage(clip.left, clip.top, clip.width(), clip.height())
            val graphics = area.createGraphics()
            try {
                graphics.transform(toPixels)
                OverlayRenderer(renderer.document, graphics).draw(index, target)
            } finally {
                graphics.dispose()
            }
        }

        override fun close() {
            checkOpen()
            renderer.openPage = null
        }

        private fun checkOpen() = check(renderer.openPage === this) { "Already closed" }

        companion object {
            const val RENDER_MODE_FOR_DISPLAY = 1
            const val RENDER_MODE_FOR_PRINT = 2
        }
    }

    private companion object {
        /** Held here because java.util.logging forgets the level of a logger nobody references. */
        private val loggers = listOf("org.apache.pdfbox", "org.apache.fontbox").map { name ->
            Logger.getLogger(name).apply { level = Level.SEVERE }
        }
    }
}

/** Draws over what [graphics] already shows; PDFBox would clear it first. */
private class OverlayRenderer(document: PDDocument, private val graphics: Graphics2D) : PDFRenderer(document) {
    init {
        isSubsamplingAllowed = true
    }

    fun draw(index: Int, target: RenderDestination) {
        graphics.clip = Rectangle()
        renderPageToGraphics(index, graphics, 1f, 1f, target)
    }

    /** Called between the clearing and the drawing. */
    override fun createPageDrawer(parameters: PageDrawerParameters): PageDrawer {
        graphics.clip = null
        return super.createPageDrawer(parameters)
    }
}
