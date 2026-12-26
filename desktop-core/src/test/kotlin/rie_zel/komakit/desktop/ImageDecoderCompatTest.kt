package rie_zel.komakit.desktop

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Rect
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTimeoutPreemptively
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.awt.Transparency
import java.awt.color.ColorSpace
import java.awt.image.BufferedImage
import java.awt.image.ComponentColorModel
import java.awt.image.DataBuffer
import java.awt.image.Raster
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.URLClassLoader
import java.time.Duration
import java.util.Base64
import javax.imageio.IIOImage
import javax.imageio.ImageIO
import ca.mpreg.imagedecoder.ImageDecoder as MpregImageDecoder
import eu.kanade.tachiyomi.util.ImageDecoder as UtilImageDecoder
import tachiyomi.decoder.ImageDecoder as TachiyomiImageDecoder

class ImageDecoderCompatTest {
    private val lossyRedWebp: ByteArray =
        Base64.getDecoder().decode("UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoEAAQAAUAmJaACdLoB+AADsAD+8ut//NgVzXPv9//S4P0uD9Lg/9KQAAA=")
    private val losslessGreenWebp: ByteArray =
        Base64.getDecoder().decode("UklGRhwAAABXRUJQVlA4TA8AAAAvA8AAAAfQ/4j+ByKi/wEA")
    private val alphaBlueWebp: ByteArray =
        Base64.getDecoder().decode("UklGRhwAAABXRUJQVlA4TA8AAAAvA8AAEAcQ0f8CBiKi/wEA")

    private val fakeAvif: ByteArray = byteArrayOf(
        0x00, 0x00, 0x00, 0x1C,
        'f'.code.toByte(), 't'.code.toByte(), 'y'.code.toByte(), 'p'.code.toByte(),
        'a'.code.toByte(), 'v'.code.toByte(), 'i'.code.toByte(), 'f'.code.toByte(),
    )
    private val fakeHeif: ByteArray = byteArrayOf(
        0x00, 0x00, 0x00, 0x1C,
        'f'.code.toByte(), 't'.code.toByte(), 'y'.code.toByte(), 'p'.code.toByte(),
        'h'.code.toByte(), 'e'.code.toByte(), 'i'.code.toByte(), 'c'.code.toByte(),
    )
    private val fakeJxl: ByteArray = byteArrayOf(0xFF.toByte(), 0x0A, 0x00, 0x00)

    @Test
    fun `bitmap factory decodes lossy lossless and alpha webp`() {
        val lossy = assertNotNullBitmap(BitmapFactory.decodeByteArray(lossyRedWebp, 0, lossyRedWebp.size))
        assertEquals(4, lossy.width)
        assertEquals(4, lossy.height)
        val redPixel = lossy.getPixel(1, 1)
        assertTrue(Color.red(redPixel) > 200, "expected red channel > 200, got ${Color.red(redPixel)}")
        assertTrue(Color.green(redPixel) < 60, "expected green channel < 60, got ${Color.green(redPixel)}")
        assertTrue(Color.blue(redPixel) < 60, "expected blue channel < 60, got ${Color.blue(redPixel)}")

        val lossless = assertNotNullBitmap(BitmapFactory.decodeByteArray(losslessGreenWebp, 0, losslessGreenWebp.size))
        assertEquals(4, lossless.width)
        assertEquals(4, lossless.height)
        val greenPixel = lossless.getPixel(2, 2)
        assertEquals(255, Color.alpha(greenPixel))
        assertEquals(0, Color.red(greenPixel))
        assertEquals(255, Color.green(greenPixel))
        assertEquals(0, Color.blue(greenPixel))

        val alpha = assertNotNullBitmap(BitmapFactory.decodeByteArray(alphaBlueWebp, 0, alphaBlueWebp.size))
        assertEquals(4, alpha.width)
        assertEquals(4, alpha.height)
        val blueAlphaPixel = alpha.getPixel(0, 0)
        assertTrue(Color.alpha(blueAlphaPixel) in 120..136, "expected ~50% alpha, got ${Color.alpha(blueAlphaPixel)}")
        assertEquals(0, Color.red(blueAlphaPixel))
        assertEquals(0, Color.green(blueAlphaPixel))
        assertEquals(255, Color.blue(blueAlphaPixel))
    }

    @Test
    fun `bitmap factory decodes webp bounds only and with custom context classloader`() {
        val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        val thread = Thread.currentThread()
        val prev = thread.contextClassLoader
        try {
            thread.contextClassLoader = URLClassLoader(emptyArray(), null)
            val result = BitmapFactory.decodeByteArray(losslessGreenWebp, 0, losslessGreenWebp.size, opts)
            assertNull(result)
            assertEquals(4, opts.outWidth)
            assertEquals(4, opts.outHeight)
            assertEquals("image/webp", opts.outMimeType)
        } finally {
            thread.contextClassLoader = prev
        }

        val sampledOpts = BitmapFactory.Options().apply { inSampleSize = 2 }
        val sampled = assertNotNullBitmap(BitmapFactory.decodeByteArray(losslessGreenWebp, 0, losslessGreenWebp.size, sampledOpts))
        assertEquals(2, sampled.width)
        assertEquals(2, sampled.height)
    }

    @Test
    fun `tachiyomi image decoder handles webp crop sample and recycle`() {
        assertEquals(
            TachiyomiImageDecoder.ImageType(TachiyomiImageDecoder.Format.Webp, false),
            TachiyomiImageDecoder.findType(losslessGreenWebp),
        )
        assertEquals(TachiyomiImageDecoder.Format.Avif, TachiyomiImageDecoder.Format.from(5))
        assertEquals(
            TachiyomiImageDecoder.Format.Heif,
            TachiyomiImageDecoder.ImageType(4, false).format,
        )

        val decoder = TachiyomiImageDecoder.newInstance(ByteArrayInputStream(losslessGreenWebp))
        assertNotNull(decoder)
        decoder!!
        assertEquals(4, decoder.width)
        assertEquals(4, decoder.height)
        assertFalse(decoder.isRecycled)

        val cropped = assertNotNullBitmap(decoder.decode(Rect(1, 1, 3, 3)))
        assertEquals(2, cropped.width)
        assertEquals(2, cropped.height)
        assertEquals(255, Color.green(cropped.getPixel(0, 0)))

        decoder.recycle()
        assertTrue(decoder.isRecycled)
        assertNull(decoder.decode())
    }

    @Test
    fun `mpreg image decoder produces direct rgba premultiplied buffer for copyPixelsFromBuffer`() {
        MpregImageDecoder.open(ByteArrayInputStream(alphaBlueWebp)).use { decoder ->
            assertFalse(decoder.isHdr())
            val frame = decoder.decodeNext()
            assertNotNull(frame)
            frame!!.use {
                assertEquals(4, it.width)
                assertEquals(4, it.height)
                assertTrue(it.image.isDirect)

                val bmp = Bitmap.createBitmap(it.width, it.height, Bitmap.Config.ARGB_8888)
                bmp.copyPixelsFromBuffer(it.image)
                val p = bmp.getPixel(0, 0)
                assertTrue(Color.alpha(p) in 120..136, "expected ~50% alpha, got ${Color.alpha(p)}")
                assertEquals(0, Color.red(p))
                assertEquals(0, Color.green(p))
                assertEquals(255, Color.blue(p))
            }
            assertNull(decoder.decodeNext())
        }
    }

    @Test
    fun `util image decoder decodes webp`() {
        val bmp = UtilImageDecoder.decode(ByteArrayInputStream(losslessGreenWebp))
        assertEquals(4, bmp.width)
        assertEquals(4, bmp.height)
        assertEquals(255, Color.green(bmp.getPixel(0, 0)))
    }

    @Test
    fun `unsupported formats throw IOException naming the format`() {
        val cases = listOf(
            "Avif" to fakeAvif,
            "Heif" to fakeHeif,
            "Jxl" to fakeJxl,
        )
        for ((name, bytes) in cases) {
            val tEx = assertThrows(IOException::class.java) {
                TachiyomiImageDecoder.newInstance(ByteArrayInputStream(bytes))
            }
            assertTrue(tEx.message.orEmpty().contains(name, ignoreCase = true), "expected '$name' in '${tEx.message}'")

            val mEx = assertThrows(IOException::class.java) {
                MpregImageDecoder.open(ByteArrayInputStream(bytes)).use { it.decodeNext() }
            }
            assertTrue(mEx.message.orEmpty().contains(name, ignoreCase = true), "expected '$name' in '${mEx.message}'")

            val uEx = assertThrows(IOException::class.java) {
                UtilImageDecoder.decode(ByteArrayInputStream(bytes))
            }
            assertTrue(uEx.message.orEmpty().contains(name, ignoreCase = true), "expected '$name' in '${uEx.message}'")
        }
    }

    private fun encode(format: String, image: BufferedImage): ByteArray =
        ByteArrayOutputStream().also { assertTrue(ImageIO.write(image, format, it)) }.toByteArray()

    /** A 12 x 12 png of one grey, with an alpha channel when [alpha] is given. */
    private fun greyPng(grey: Int, alpha: Int? = null, type: Int = DataBuffer.TYPE_BYTE): ByteArray {
        val transparency = if (alpha == null) Transparency.OPAQUE else Transparency.TRANSLUCENT
        val space = ColorSpace.getInstance(ColorSpace.CS_GRAY)
        val model = ComponentColorModel(space, alpha != null, false, transparency, type)
        val raster = model.createCompatibleWritableRaster(12, 12)
        val sample = listOfNotNull(grey, alpha).toIntArray()
        for (y in 0 until 12) for (x in 0 until 12) raster.setPixel(x, y, sample)
        return encode("png", BufferedImage(model, raster, false, null))
    }

    private fun photo() = BufferedImage(64, 48, BufferedImage.TYPE_INT_RGB).apply {
        for (y in 0 until height) for (x in 0 until width) setRGB(x, y, Color.rgb(x * 4, y * 5, (x * y) % 256))
    }

    /** Inverted samples, as Photoshop writes them, with the Adobe segment that says whether they are YCCK. */
    private fun cmykJpeg(vararg stored: Int, ycck: Boolean = false): ByteArray {
        val raster = Raster.createInterleavedRaster(DataBuffer.TYPE_BYTE, 16, 16, 4, null)
        for (y in 0 until 16) for (x in 0 until 16) raster.setPixel(x, y, stored)
        val out = ByteArrayOutputStream()
        val writer = ImageIO.getImageWritersByFormatName("jpeg").next()
        ImageIO.createImageOutputStream(out).use {
            writer.output = it
            writer.write(null, IIOImage(raster, null, null), null)
        }
        writer.dispose()
        val jpeg = out.toByteArray()
        val adobe = byteArrayOf(0xFF.toByte(), 0xEE.toByte(), 0, 14) + "Adobe".toByteArray() +
            byteArrayOf(0, 100, 0, 0, 0, 0, if (ycck) 2 else 0)
        return jpeg.copyOf(2) + adobe + jpeg.copyOfRange(2, jpeg.size)
    }

    private fun decode(bytes: ByteArray, sampleSize: Int = 1): Bitmap? = BitmapFactory.decodeByteArray(
        bytes,
        0,
        bytes.size,
        BitmapFactory.Options().apply { inSampleSize = sampleSize },
    )

    private fun assertPixel(expected: String, bitmap: Bitmap?, message: String) =
        assertEquals(expected, "%08X".format(assertNotNullBitmap(bitmap).getPixel(1, 1)), message)

    @Test
    fun `grey png keeps its samples`() {
        val withAlpha = greyPng(0x64, 0x80)
        val withAlpha16 = greyPng(0x6464, 0x8080, DataBuffer.TYPE_USHORT)
        val opaque16 = greyPng(0x6464, type = DataBuffer.TYPE_USHORT)
        for (sample in listOf(1, 2)) {
            assertPixel("80646464", decode(withAlpha, sample), "8 bit, sample $sample")
            assertPixel("80646464", decode(withAlpha16, sample), "16 bit, sample $sample")
            assertPixel("FF646464", decode(greyPng(0x64), sample), "opaque, sample $sample")
            assertPixel("FF646464", decode(opaque16, sample), "opaque 16 bit, sample $sample")
            val decoder = TachiyomiImageDecoder.newInstance(ByteArrayInputStream(withAlpha))!!
            assertPixel("80646464", decoder.decode(sampleSize = sample), "whole, sample $sample")
            assertPixel("80646464", decoder.decode(Rect(2, 2, 10, 10), sample), "region, sample $sample")
        }
    }

    @Test
    fun `cmyk and ycck jpeg decode to the right colors`() {
        fun assertColor(red: Int, green: Int, blue: Int, jpeg: ByteArray) {
            val pixel = assertNotNullBitmap(decode(jpeg)).getPixel(8, 8)
            val message = "%08X".format(pixel)
            assertEquals(red.toDouble(), Color.red(pixel).toDouble(), 3.0, message)
            assertEquals(green.toDouble(), Color.green(pixel).toDouble(), 3.0, message)
            assertEquals(blue.toDouble(), Color.blue(pixel).toDouble(), 3.0, message)
        }
        assertColor(100, 100, 100, cmykJpeg(255, 255, 255, 100))
        assertColor(100, 255, 200, cmykJpeg(100, 255, 200, 255))
        // YCC holds the inks themselves, not inverted like K: this is no ink but black.
        assertColor(100, 100, 100, cmykJpeg(0, 128, 128, 100, ycck = true))
    }

    @Test
    fun `other jpegs decode like the jdk does`() {
        val grey = BufferedImage(64, 48, BufferedImage.TYPE_BYTE_GRAY)
        grey.createGraphics().drawImage(photo(), 0, 0, null)
        for (image in listOf(photo(), grey)) {
            val jpeg = encode("jpeg", image)
            val reader = ImageIO.getImageReadersByFormatName("jpeg").asSequence()
                .first { it.javaClass.name.startsWith("com.sun.") }
            val expected = BufferedImage(64, 48, BufferedImage.TYPE_INT_ARGB)
            ImageIO.createImageInputStream(ByteArrayInputStream(jpeg)).use {
                reader.input = it
                expected.createGraphics().drawImage(reader.read(0), 0, 0, null)
            }
            reader.dispose()
            val pixels = IntArray(64 * 48)
            assertNotNullBitmap(decode(jpeg)).getPixels(pixels, 0, 64, 0, 0, 64, 48)
            assertTrue(expected.getRGB(0, 0, 64, 48, null, 0, 64).contentEquals(pixels))
        }
    }

    @Test
    fun `corrupt images are null with no size`() {
        val png = encode("png", photo())
        val jpeg = encode("jpeg", photo())
        val cases = mapOf(
            "empty" to ByteArray(0),
            "text" to "not an image".toByteArray(),
            "png signature" to png.copyOf(8),
            "png header" to png.copyOf(20),
            "jpeg marker" to jpeg.copyOf(4),
            "jpeg header" to jpeg.copyOf(60),
            "webp header" to losslessGreenWebp.copyOf(14),
        )
        for ((name, bytes) in cases) {
            val opts = BitmapFactory.Options().apply {
                inJustDecodeBounds = true
                outWidth = 5
                outHeight = 5
                outMimeType = "image/old"
            }
            assertNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts), name)
            assertEquals(listOf(-1, -1, null), listOf(opts.outWidth, opts.outHeight, opts.outMimeType), name)
            assertNull(decode(bytes), name)
        }
        assertNull(decode(png.copyOf(png.size / 2)), "half a png")
    }

    @Test
    fun `sample size is rounded down to a power of two and the type is set`() {
        val png = greyPng(0x64)
        val widths = listOf(-1, 0, 1, 2, 3, 4, 7, 100).map { assertNotNullBitmap(decode(png, it)).width }
        assertEquals(listOf(12, 12, 12, 6, 6, 3, 3, 1), widths)

        val images = mapOf("image/png" to png, "image/jpeg" to encode("jpeg", photo()), "image/webp" to losslessGreenWebp)
        for ((type, bytes) in images) {
            val opts = BitmapFactory.Options().apply { inSampleSize = 3 }
            val bitmap = assertNotNullBitmap(BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts))
            assertEquals(type, opts.outMimeType)
            assertEquals(listOf(bitmap.width, bitmap.height), listOf(opts.outWidth, opts.outHeight))
        }

        val decoder = TachiyomiImageDecoder.newInstance(ByteArrayInputStream(png))!!
        assertEquals(4, decoder.decode(sampleSize = 3)!!.width)
        assertEquals(3, decoder.decode(Rect(0, 0, 9, 9), 3)!!.width)
    }

    @Test
    fun `a broken png chunk length ends the search for animation`() {
        val signature = encode("png", photo()).copyOf(8)
        fun chunk(length: Int, type: String) =
            ByteArray(4) { (length ushr (24 - 8 * it)).toByte() } + type.toByteArray()
        for (length in listOf(-12, -1, Int.MIN_VALUE, Int.MAX_VALUE, 1000)) {
            val type = assertTimeoutPreemptively<TachiyomiImageDecoder.ImageType?>(Duration.ofSeconds(5)) {
                TachiyomiImageDecoder.findType(signature + chunk(length, "teXt") + ByteArray(8))
            }
            assertEquals(TachiyomiImageDecoder.ImageType(TachiyomiImageDecoder.Format.Png, false), type, "$length")
        }
        val animated = signature + chunk(0, "teXt") + ByteArray(4) + chunk(8, "acTL") + ByteArray(12)
        assertTrue(TachiyomiImageDecoder.findType(animated)!!.isAnimated)
    }

    private fun assertNotNullBitmap(bitmap: Bitmap?): Bitmap {
        assertNotNull(bitmap)
        return bitmap!!
    }
}
