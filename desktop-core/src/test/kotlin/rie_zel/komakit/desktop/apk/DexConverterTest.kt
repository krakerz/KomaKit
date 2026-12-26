package rie_zel.komakit.desktop.apk

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class DexConverterTest {

    @TempDir
    lateinit var tmp: File

    private val cacheDir get() = File(tmp, "cache")

    @Test
    fun `converter version is derived and stable`() {
        val version = DexConverter.derivedVersion
        assertTrue(version.matches(Regex("d2j-[0-9a-f]{16}")), version)
        assertEquals(version, DexConverter.derivedVersion)
    }

    @Test
    fun `failed conversion caches nothing`() {
        val converter = DexConverter(cacheDir)
        assertThrows(ApkValidationException::class.java) {
            converter.convert(apk("garbage".toByteArray()), "sha")
        }
        assertEquals(emptyList<String>(), cacheDir.list()?.toList())
    }

    @Test
    fun `conversion replaces other versions and clears stale errors`() {
        val apk = apk(emptyDex())
        val converter = DexConverter(cacheDir)
        val current = converter.cacheKey("sha")
        val stale = listOf("sha-old.jar", "sha-old.errors.txt", "$current.errors.txt").map { File(cacheDir, it) }
        stale.forEach { it.writeText("x") }
        val unrelated = File(cacheDir, "other-old.jar").apply { writeText("x") }

        val (jar, hit) = converter.convert(apk, "sha")

        assertFalse(hit)
        assertEquals(setOf(jar.name, unrelated.name), cacheDir.list()?.toSet())
        assertTrue(converter.convert(apk, "sha").second)
    }

    private fun apk(dex: ByteArray): File {
        val file = File(tmp, "x.apk")
        ZipOutputStream(file.outputStream()).use {
            it.putNextEntry(ZipEntry("classes.dex"))
            it.write(dex)
            it.closeEntry()
        }
        return file
    }

    /** A header-only dex with no classes. */
    private fun emptyDex(): ByteArray {
        val size = 0x70
        return ByteBuffer.allocate(size).order(ByteOrder.LITTLE_ENDIAN)
            .put("dex\n035\u0000".toByteArray())
            .putInt(32, size)
            .putInt(36, size)
            .putInt(40, 0x12345678)
            .array()
    }
}
