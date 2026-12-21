@file:Suppress("unused")

package android.graphics

import java.awt.Graphics2D
import java.awt.RenderingHints
import java.awt.image.BufferedImage
import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import javax.imageio.IIOImage
import javax.imageio.ImageIO
import javax.imageio.ImageWriteParam
import java.awt.Color as AwtColor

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
    fun set(left: Int, top: Int, right: Int, bottom: Int) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }
    fun setEmpty() = set(0, 0, 0, 0)
}

class RectF @JvmOverloads constructor(
    @JvmField var left: Float = 0f,
    @JvmField var top: Float = 0f,
    @JvmField var right: Float = 0f,
    @JvmField var bottom: Float = 0f,
) {
    constructor(src: Rect) : this(src.left.toFloat(), src.top.toFloat(), src.right.toFloat(), src.bottom.toFloat())
    fun width(): Float = right - left
    fun height(): Float = bottom - top
    fun set(left: Float, top: Float, right: Float, bottom: Float) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }
}

object Color {
    const val BLACK = 0xFF000000.toInt()
    const val WHITE = 0xFFFFFFFF.toInt()
    const val TRANSPARENT = 0x00000000
    const val RED = 0xFFFF0000.toInt()
    const val GREEN = 0xFF00FF00.toInt()
    const val BLUE = 0xFF0000FF.toInt()

    @JvmStatic fun alpha(color: Int): Int = (color ushr 24) and 0xFF

    @JvmStatic fun red(color: Int): Int = (color ushr 16) and 0xFF

    @JvmStatic fun green(color: Int): Int = (color ushr 8) and 0xFF

    @JvmStatic fun blue(color: Int): Int = color and 0xFF

    @JvmStatic fun argb(a: Int, r: Int, g: Int, b: Int): Int =
        ((a and 0xFF) shl 24) or ((r and 0xFF) shl 16) or ((g and 0xFF) shl 8) or (b and 0xFF)

    @JvmStatic fun rgb(r: Int, g: Int, b: Int): Int = argb(255, r, g, b)
}

open class Paint @JvmOverloads constructor(flags: Int = 0) {
    enum class Style { FILL, STROKE, FILL_AND_STROKE }

    var color: Int = Color.BLACK
    var alpha: Int = 255
    var style: Style = Style.FILL
    var strokeWidth: Float = 1f
    var isAntiAlias: Boolean = (flags and ANTI_ALIAS_FLAG) != 0
    var isFilterBitmap: Boolean = (flags and FILTER_BITMAP_FLAG) != 0
    var isDither: Boolean = false
    var textSize: Float = 12f
    var xfermode: Xfermode? = null

    fun set(src: Paint) {
        color = src.color
        alpha = src.alpha
        style = src.style
        strokeWidth = src.strokeWidth
        isAntiAlias = src.isAntiAlias
        isFilterBitmap = src.isFilterBitmap
        isDither = src.isDither
        textSize = src.textSize
        xfermode = src.xfermode
    }

    companion object {
        const val ANTI_ALIAS_FLAG = 0x01
        const val FILTER_BITMAP_FLAG = 0x02
        const val DITHER_FLAG = 0x04
    }
}

open class Xfermode
object PorterDuff {
    enum class Mode { CLEAR, SRC, DST, SRC_OVER, DST_OVER, SRC_IN, DST_IN, SRC_OUT, DST_OUT, MULTIPLY }
}
class PorterDuffXfermode(val mode: PorterDuff.Mode) : Xfermode()

class Matrix {
    private val delegate = java.awt.geom.AffineTransform()
    fun reset() = delegate.setToIdentity()
    fun postScale(sx: Float, sy: Float): Boolean {
        delegate.preConcatenate(java.awt.geom.AffineTransform.getScaleInstance(sx.toDouble(), sy.toDouble()))
        return true
    }
    fun postRotate(degrees: Float): Boolean {
        delegate.preConcatenate(java.awt.geom.AffineTransform.getRotateInstance(Math.toRadians(degrees.toDouble())))
        return true
    }
    fun postTranslate(dx: Float, dy: Float): Boolean {
        delegate.preConcatenate(java.awt.geom.AffineTransform.getTranslateInstance(dx.toDouble(), dy.toDouble()))
        return true
    }
    internal fun toAffineTransform(): java.awt.geom.AffineTransform = java.awt.geom.AffineTransform(delegate)
}

/**
 * BufferedImage-backed android.graphics.Bitmap for descrambling, cropping, and re-encoding manga pages.
 */
class Bitmap internal constructor(
    internal val image: BufferedImage,
    val config: Config = Config.ARGB_8888,
) {
    enum class Config { ALPHA_8, RGB_565, ARGB_4444, ARGB_8888, HARDWARE }
    enum class CompressFormat { JPEG, PNG, WEBP, WEBP_LOSSY, WEBP_LOSSLESS }

    val width: Int get() = image.width
    val height: Int get() = image.height
    var isRecycled: Boolean = false
        private set

    fun getPixel(x: Int, y: Int): Int = image.getRGB(x, y)
    fun setPixel(x: Int, y: Int, color: Int) = image.setRGB(x, y, color)

    fun getPixels(pixels: IntArray, offset: Int, stride: Int, x: Int, y: Int, width: Int, height: Int) {
        image.getRGB(x, y, width, height, pixels, offset, stride)
    }

    fun setPixels(pixels: IntArray, offset: Int, stride: Int, x: Int, y: Int, width: Int, height: Int) {
        image.setRGB(x, y, width, height, pixels, offset, stride)
    }

    fun eraseColor(color: Int) {
        val g = image.createGraphics()
        try {
            g.color = AwtColor(color, true)
            g.fillRect(0, 0, width, height)
        } finally {
            g.dispose()
        }
    }

    fun compress(format: CompressFormat, quality: Int, stream: OutputStream): Boolean {
        val formatName = when (format) {
            CompressFormat.JPEG -> "jpeg"
            CompressFormat.PNG -> "png"
            CompressFormat.WEBP, CompressFormat.WEBP_LOSSY, CompressFormat.WEBP_LOSSLESS -> "png"
        }
        val toWrite = if (formatName == "jpeg" && image.type != BufferedImage.TYPE_INT_RGB) {
            BufferedImage(width, height, BufferedImage.TYPE_INT_RGB).also { rgb ->
                val g = rgb.createGraphics()
                g.color = AwtColor.WHITE
                g.fillRect(0, 0, width, height)
                g.drawImage(image, 0, 0, null)
                g.dispose()
            }
        } else {
            image
        }

        if (formatName == "jpeg") {
            val writers = ImageIO.getImageWritersByFormatName("jpeg")
            if (writers.hasNext()) {
                val writer = writers.next()
                ImageIO.createImageOutputStream(stream).use { ios ->
                    writer.output = ios
                    val param = writer.defaultWriteParam
                    param.compressionMode = ImageWriteParam.MODE_EXPLICIT
                    param.compressionQuality = (quality.coerceIn(0, 100) / 100f)
                    writer.write(null, IIOImage(toWrite, null, null), param)
                }
                writer.dispose()
                return true
            }
        }
        return ImageIO.write(toWrite, formatName, stream)
    }

    fun copy(config: Config, isMutable: Boolean): Bitmap {
        val out = BufferedImage(width, height, imageType(config))
        val g = out.createGraphics()
        g.drawImage(image, 0, 0, null)
        g.dispose()
        return Bitmap(out, config)
    }

    fun recycle() {
        isRecycled = true
    }

    companion object {
        private fun imageType(config: Config): Int = when (config) {
            Config.RGB_565 -> BufferedImage.TYPE_USHORT_565_RGB
            else -> BufferedImage.TYPE_INT_ARGB
        }

        @JvmStatic
        fun createBitmap(width: Int, height: Int, config: Config): Bitmap {
            require(width > 0 && height > 0) { "Bitmap dimensions must be positive: ${width}x$height" }
            return Bitmap(BufferedImage(width, height, imageType(config)), config)
        }

        @JvmStatic
        fun createBitmap(source: Bitmap, x: Int, y: Int, width: Int, height: Int): Bitmap {
            require(width > 0 && height > 0) { "Crop dimensions must be positive: ${width}x$height" }
            val sub = source.image.getSubimage(x, y, width, height)
            val copy = BufferedImage(width, height, BufferedImage.TYPE_INT_ARGB)
            val g = copy.createGraphics()
            g.drawImage(sub, 0, 0, null)
            g.dispose()
            return Bitmap(copy, source.config)
        }

        @JvmStatic
        fun createScaledBitmap(src: Bitmap, dstWidth: Int, dstHeight: Int, filter: Boolean): Bitmap {
            val out = BufferedImage(dstWidth, dstHeight, BufferedImage.TYPE_INT_ARGB)
            val g = out.createGraphics()
            if (filter) {
                g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR)
            }
            g.drawImage(src.image, 0, 0, dstWidth, dstHeight, null)
            g.dispose()
            return Bitmap(out, src.config)
        }
    }
}

open class Canvas @JvmOverloads constructor(private var bitmap: Bitmap? = null) {
    fun setBitmap(bitmap: Bitmap?) {
        this.bitmap = bitmap
    }

    fun getWidth(): Int = bitmap?.width ?: 0
    fun getHeight(): Int = bitmap?.height ?: 0

    private inline fun withGraphics(paint: Paint?, block: (Graphics2D) -> Unit) {
        val img = bitmap?.image ?: return
        val g = img.createGraphics()
        try {
            if (paint?.isAntiAlias == true) {
                g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
            }
            if (paint?.isFilterBitmap == true) {
                g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR)
            }
            if (paint != null) {
                g.color = AwtColor(paint.color, true)
                g.stroke = java.awt.BasicStroke(paint.strokeWidth)
            }
            block(g)
        } finally {
            g.dispose()
        }
    }

    fun drawBitmap(src: Bitmap, srcRect: Rect?, dstRect: Rect, paint: Paint?) {
        withGraphics(paint) { g ->
            if (srcRect == null) {
                g.drawImage(src.image, dstRect.left, dstRect.top, dstRect.right, dstRect.bottom, 0, 0, src.width, src.height, null)
            } else {
                g.drawImage(
                    src.image,
                    dstRect.left, dstRect.top, dstRect.right, dstRect.bottom,
                    srcRect.left, srcRect.top, srcRect.right, srcRect.bottom,
                    null,
                )
            }
        }
    }

    fun drawBitmap(src: Bitmap, srcRect: Rect?, dstRect: RectF, paint: Paint?) {
        drawBitmap(src, srcRect, Rect(dstRect.left.toInt(), dstRect.top.toInt(), dstRect.right.toInt(), dstRect.bottom.toInt()), paint)
    }

    fun drawBitmap(src: Bitmap, left: Float, top: Float, paint: Paint?) {
        withGraphics(paint) { g ->
            g.drawImage(src.image, left.toInt(), top.toInt(), null)
        }
    }

    fun drawBitmap(src: Bitmap, matrix: Matrix, paint: Paint?) {
        withGraphics(paint) { g ->
            g.drawImage(src.image, matrix.toAffineTransform(), null)
        }
    }

    fun drawColor(color: Int) {
        bitmap?.eraseColor(color)
    }

    fun drawRect(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) {
        withGraphics(paint) { g ->
            val x = left.toInt()
            val y = top.toInt()
            val w = (right - left).toInt()
            val h = (bottom - top).toInt()
            when (paint.style) {
                Paint.Style.STROKE -> g.drawRect(x, y, w, h)
                Paint.Style.FILL -> g.fillRect(x, y, w, h)
                Paint.Style.FILL_AND_STROKE -> {
                    g.fillRect(x, y, w, h)
                    g.drawRect(x, y, w, h)
                }
            }
        }
    }

    fun drawRect(rect: Rect, paint: Paint) =
        drawRect(rect.left.toFloat(), rect.top.toFloat(), rect.right.toFloat(), rect.bottom.toFloat(), paint)
}

object BitmapFactory {
    class Options {
        @JvmField var inJustDecodeBounds: Boolean = false

        @JvmField var inSampleSize: Int = 1

        @JvmField var inPreferredConfig: Bitmap.Config = Bitmap.Config.ARGB_8888

        @JvmField var inMutable: Boolean = false

        @JvmField var outWidth: Int = -1

        @JvmField var outHeight: Int = -1

        @JvmField var outMimeType: String? = null
    }

    @JvmStatic
    @JvmOverloads
    fun decodeByteArray(data: ByteArray, offset: Int, length: Int, opts: Options? = null): Bitmap? {
        return decodeStream(ByteArrayInputStream(data, offset, length), null, opts)
    }

    @JvmStatic
    @JvmOverloads
    fun decodeFile(pathName: String, opts: Options? = null): Bitmap? {
        val f = File(pathName)
        if (!f.isFile) return null
        return f.inputStream().use { decodeStream(it, null, opts) }
    }

    @JvmStatic
    @JvmOverloads
    fun decodeStream(stream: InputStream?, outPadding: Rect? = null, opts: Options? = null): Bitmap? {
        if (stream == null) return null
        val bytes = stream.readBytes()
        if (opts?.inJustDecodeBounds == true) {
            ImageIO.createImageInputStream(ByteArrayInputStream(bytes)).use { iis ->
                val readers = ImageIO.getImageReaders(iis)
                if (!readers.hasNext()) return null
                val reader = readers.next()
                try {
                    reader.input = iis
                    opts.outWidth = reader.getWidth(0)
                    opts.outHeight = reader.getHeight(0)
                    opts.outMimeType = "image/${reader.formatName.lowercase()}"
                } finally {
                    reader.dispose()
                }
            }
            return null
        }

        val raw = ImageIO.read(ByteArrayInputStream(bytes)) ?: return null
        val sample = (opts?.inSampleSize ?: 1).coerceAtLeast(1)
        val scaled = if (sample > 1) {
            val w = (raw.width / sample).coerceAtLeast(1)
            val h = (raw.height / sample).coerceAtLeast(1)
            val dst = BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB)
            val g = dst.createGraphics()
            g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR)
            g.drawImage(raw, 0, 0, w, h, null)
            g.dispose()
            dst
        } else if (raw.type == BufferedImage.TYPE_INT_ARGB) {
            raw
        } else {
            val dst = BufferedImage(raw.width, raw.height, BufferedImage.TYPE_INT_ARGB)
            val g = dst.createGraphics()
            g.drawImage(raw, 0, 0, null)
            g.dispose()
            dst
        }
        opts?.outWidth = scaled.width
        opts?.outHeight = scaled.height
        return Bitmap(scaled, opts?.inPreferredConfig ?: Bitmap.Config.ARGB_8888)
    }
}
