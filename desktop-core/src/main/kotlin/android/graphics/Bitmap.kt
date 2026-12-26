@file:Suppress("unused")

package android.graphics

import java.awt.AlphaComposite
import java.awt.RenderingHints
import java.awt.color.ColorSpace
import java.awt.image.BufferedImage
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.Buffer
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.IntBuffer
import java.nio.ShortBuffer
import javax.imageio.IIOImage
import javax.imageio.ImageIO
import javax.imageio.ImageWriteParam
import javax.imageio.spi.IIORegistry
import javax.imageio.spi.ImageReaderSpi
import kotlin.math.roundToInt
import java.awt.Color as AwtColor

/**
 * BufferedImage-backed android.graphics.Bitmap for descrambling, cropping, and re-encoding manga pages.
 */
class Bitmap internal constructor(
    internal val image: BufferedImage,
    val config: Config = Config.ARGB_8888,
) {
    enum class Config { ALPHA_8, RGB_565, ARGB_4444, ARGB_8888, HARDWARE, RGBA_F16 }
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
            g.composite = AlphaComposite.Src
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
                // The new image is black, which is what Android shows behind transparent pixels.
                val g = rgb.createGraphics()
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

    val isMutable: Boolean get() = true
    val rowBytes: Int get() = width * bytesPerPixel(config)
    val byteCount: Int get() = rowBytes * height
    val allocationByteCount: Int get() = byteCount

    /**
     * Raw pixels in Android's memory layout for [config]: little-endian, color channels premultiplied by alpha.
     * A [ByteBuffer] is read from its position whatever its order, like the native copy does.
     */
    fun copyPixelsFromBuffer(src: Buffer) {
        val bytes = ByteArray(byteCount)
        when (src) {
            is ByteBuffer -> {
                checkRoom(src.remaining().toLong())
                src.get(bytes)
            }
            is IntBuffer -> {
                checkRoom(src.remaining() * 4L)
                IntArray(byteCount / 4).also { src.get(it) }.let { little(bytes).asIntBuffer().put(it) }
            }
            is ShortBuffer -> {
                checkRoom(src.remaining() * 2L)
                ShortArray(byteCount / 2).also { src.get(it) }.let { little(bytes).asShortBuffer().put(it) }
            }
            else -> throw RuntimeException("unsupported Buffer subclass")
        }
        val data = little(bytes)
        val pixels = IntArray(width * height) { readPixel(data) }
        image.setRGB(0, 0, width, height, pixels, 0, width)
    }

    fun copyPixelsToBuffer(dst: Buffer) {
        val bytes = ByteArray(byteCount)
        val data = little(bytes)
        image.getRGB(0, 0, width, height, null, 0, width).forEach { writePixel(data, it) }
        when (dst) {
            is ByteBuffer -> {
                checkRoom(dst.remaining().toLong())
                dst.put(bytes)
            }
            is IntBuffer -> {
                checkRoom(dst.remaining() * 4L)
                dst.put(IntArray(byteCount / 4).also { little(bytes).asIntBuffer().get(it) })
            }
            is ShortBuffer -> {
                checkRoom(dst.remaining() * 2L)
                dst.put(ShortArray(byteCount / 2).also { little(bytes).asShortBuffer().get(it) })
            }
            else -> throw RuntimeException("unsupported Buffer subclass")
        }
    }

    private fun checkRoom(available: Long) {
        if (available < byteCount) throw RuntimeException("Buffer not large enough for pixels")
    }

    private fun little(bytes: ByteArray): ByteBuffer = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)

    private fun readPixel(data: ByteBuffer): Int = when (config) {
        Config.ALPHA_8 -> (data.get().toInt() and 0xFF) shl 24
        Config.RGB_565 -> {
            val v = data.getShort().toInt() and 0xFFFF
            Color.rgb((v shr 11) * 255 / 31, (v shr 5 and 0x3F) * 255 / 63, (v and 0x1F) * 255 / 31)
        }
        Config.ARGB_4444 -> {
            val v = data.getShort().toInt() and 0xFFFF
            unpremultiply((v and 0xF) * 17, (v shr 12) * 17, (v shr 8 and 0xF) * 17, (v shr 4 and 0xF) * 17)
        }
        Config.RGBA_F16 -> {
            val r = channel(data.getShort())
            val g = channel(data.getShort())
            val b = channel(data.getShort())
            unpremultiply(channel(data.getShort()), r, g, b)
        }
        else -> {
            val v = data.getInt()
            unpremultiply(v ushr 24, v and 0xFF, v shr 8 and 0xFF, v shr 16 and 0xFF)
        }
    }

    private fun writePixel(data: ByteBuffer, argb: Int) {
        val a = Color.alpha(argb)
        val r = (Color.red(argb) * a + 127) / 255
        val g = (Color.green(argb) * a + 127) / 255
        val b = (Color.blue(argb) * a + 127) / 255
        when (config) {
            Config.ALPHA_8 -> data.put(a.toByte())
            Config.RGB_565 -> data.putShort(((r shr 3 shl 11) or (g shr 2 shl 5) or (b shr 3)).toShort())
            Config.ARGB_4444 -> data.putShort(((r shr 4 shl 12) or (g shr 4 shl 8) or (b shr 4 shl 4) or (a shr 4)).toShort())
            Config.RGBA_F16 -> intArrayOf(r, g, b, a).forEach { data.putShort(java.lang.Float.floatToFloat16(it / 255f)) }
            else -> data.putInt((a shl 24) or (b shl 16) or (g shl 8) or r)
        }
    }

    private fun channel(half: Short): Int = (java.lang.Float.float16ToFloat(half) * 255f).roundToInt().coerceIn(0, 255)

    private fun unpremultiply(a: Int, r: Int, g: Int, b: Int): Int {
        if (a == 0) return 0
        fun straight(c: Int) = ((c * 255 + a / 2) / a).coerceAtMost(255)
        return Color.argb(a, straight(r), straight(g), straight(b))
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
        private fun bytesPerPixel(config: Config): Int = when (config) {
            Config.ALPHA_8 -> 1
            Config.RGB_565, Config.ARGB_4444 -> 2
            Config.RGBA_F16 -> 8
            else -> 4
        }

        @JvmStatic
        fun createBitmap(colors: IntArray, width: Int, height: Int, config: Config): Bitmap =
            createBitmap(colors, 0, width, width, height, config)

        @JvmStatic
        fun createBitmap(colors: IntArray, offset: Int, stride: Int, width: Int, height: Int, config: Config): Bitmap =
            createBitmap(width, height, config).also { it.image.setRGB(0, 0, width, height, colors, offset, stride) }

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
            require(x >= 0) { "x must be >= 0" }
            require(y >= 0) { "y must be >= 0" }
            require(width > 0 && height > 0) { "width and height must be > 0" }
            require(width <= source.width - x) { "x + width must be <= bitmap.width()" }
            require(height <= source.height - y) { "y + height must be <= bitmap.height()" }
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

object BitmapFactory {
    @Volatile
    private var pluginsScanned = false

    private fun ensurePlugins() {
        if (pluginsScanned && ImageIO.getImageReadersByFormatName("webp").hasNext()) return
        synchronized(this) {
            if (pluginsScanned && ImageIO.getImageReadersByFormatName("webp").hasNext()) return
            val thread = Thread.currentThread()
            val previous = thread.contextClassLoader
            try {
                thread.contextClassLoader = BitmapFactory::class.java.classLoader
                ImageIO.scanForPlugins()
            } finally {
                thread.contextClassLoader = previous
            }
            preferTwelveMonkeysJpeg()
            pluginsScanned = true
        }
    }

    /** Ensure TwelveMonkeys JPEG reader handles CMYK/YCCK instead of the JDK reader. */
    private fun preferTwelveMonkeysJpeg() {
        val registry = IIORegistry.getDefaultInstance()
        val providers = registry.getServiceProviders(ImageReaderSpi::class.java, false).asSequence().toList()
        val twelveMonkeys = providers.filter { it.javaClass.name.startsWith("com.twelvemonkeys.imageio.plugins.jpeg.") }
        val jdk = providers.filter { it.javaClass.name.startsWith("com.sun.imageio.plugins.jpeg.") }
        for (preferred in twelveMonkeys) {
            for (fallback in jdk) {
                registry.setOrdering(ImageReaderSpi::class.java, preferred, fallback)
            }
        }
    }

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
        ensurePlugins()
        val bytes = stream.readBytes()
        opts?.apply {
            outWidth = -1
            outHeight = -1
            outMimeType = null
        }
        // Android has no exception for a corrupt image, only null. The readers throw unchecked ones for some.
        return try {
            decode(bytes, opts)
        } catch (_: IOException) {
            null
        } catch (_: RuntimeException) {
            null
        }
    }

    private fun decode(bytes: ByteArray, opts: Options?): Bitmap? =
        ImageIO.createImageInputStream(ByteArrayInputStream(bytes)).use { input ->
            val readers = ImageIO.getImageReaders(input)
            if (!readers.hasNext()) return null
            val reader = readers.next()
            try {
                reader.setInput(input, true, true)
                val bitmap = if (opts?.inJustDecodeBounds == true) null else toBitmap(reader.read(0), opts)
                opts?.apply {
                    val width = bitmap?.width ?: reader.getWidth(0)
                    val height = bitmap?.height ?: reader.getHeight(0)
                    outWidth = width
                    outHeight = height
                    outMimeType = "image/${reader.formatName.lowercase()}"
                }
                bitmap
            } finally {
                reader.dispose()
            }
        }

    private fun toBitmap(decoded: BufferedImage, opts: Options?): Bitmap {
        val raw = if (isGreyWithAlpha(decoded)) greyToArgb(decoded) else decoded
        val sample = Integer.highestOneBit((opts?.inSampleSize ?: 1).coerceAtLeast(1))
        val argb = if (sample == 1 && raw.type == BufferedImage.TYPE_INT_ARGB) {
            raw
        } else {
            val w = (raw.width / sample).coerceAtLeast(1)
            val h = (raw.height / sample).coerceAtLeast(1)
            val dst = BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB)
            val g = dst.createGraphics()
            g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR)
            g.drawImage(raw, 0, 0, w, h, null)
            g.dispose()
            dst
        }
        return Bitmap(argb, opts?.inPreferredConfig ?: Bitmap.Config.ARGB_8888)
    }

    private fun isGreyWithAlpha(image: BufferedImage): Boolean {
        val model = image.colorModel
        return model.colorSpace.type == ColorSpace.TYPE_GRAY && model.hasAlpha() && !model.isAlphaPremultiplied
    }

    /** Copies the samples as they are, like Android; Java takes grey with alpha for linear light and lightens it. */
    private fun greyToArgb(image: BufferedImage): BufferedImage {
        val width = image.width
        val max = (1 shl image.colorModel.getComponentSize(0)) - 1
        val grey = IntArray(width)
        val alpha = IntArray(width)
        val out = BufferedImage(width, image.height, BufferedImage.TYPE_INT_ARGB)
        fun to8Bit(sample: Int) = (sample * 255 + max / 2) / max
        for (y in 0 until image.height) {
            image.raster.getSamples(0, y, width, 1, 0, grey)
            image.raster.getSamples(0, y, width, 1, 1, alpha)
            for (x in 0 until width) {
                val v = to8Bit(grey[x])
                grey[x] = Color.argb(to8Bit(alpha[x]), v, v, v)
            }
            out.setRGB(0, y, width, 1, grey, 0, width)
        }
        return out
    }
}
