package rie_zel.komakit.desktop

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Label
import org.objectweb.asm.Opcodes
import rie_zel.komakit.desktop.extension.ChildFirstUrlClassLoader
import java.io.File
import java.lang.reflect.InvocationTargetException
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class ExtensionLibTypesTest {

    @TempDir
    lateinit var tempDir: File

    @Test
    fun `class using a newer type behind a false guard links and runs`() {
        assertEquals("unsupported", run("eu/kanade/tachiyomi/source/model/SManga\$ContentRating"))
    }

    @Test
    fun `the same class fails when the type is absent`() {
        assertThrows(NoClassDefFoundError::class.java) { run("eu/kanade/tachiyomi/source/model/SManga\$Missing") }
    }

    @Test
    fun `upstream binary names resolve from the host`() {
        val model = "eu.kanade.tachiyomi.source.model"
        val names = listOf(
            "Rating",
            "ExternalLink",
            "ExtraInfo",
            "Tracker",
            "Stats",
            "ContentRating",
            "ReadingMode",
        ).map { "$model.SManga\$$it" } +
            listOf("Thumbnail", "Stats", "ContentAccess", "ContentAccess\$Open", "ContentAccess\$Scheduled")
                .map { "$model.SChapter\$$it" } +
            listOf(
                "eu.kanade.tachiyomi.source.SourceMigrator\$Entry",
                "eu.kanade.tachiyomi.source.SourceMigrators",
                "eu.kanade.tachiyomi.source.ResolvableSource\$Resource\$Manga",
                "eu.kanade.tachiyomi.network.JavaScriptEngine",
                "eu.kanade.tachiyomi.util.ImageDecoder",
            )
        ChildFirstUrlClassLoader(emptyArray(), javaClass.classLoader).use { loader ->
            names.forEach { assertEquals(javaClass.classLoader, loader.loadClass(it).classLoader, it) }
        }
    }

    /** Verifying the `invokevirtual Enum.name()` needs [type] loaded even though the branch never runs. */
    private fun run(type: String): String {
        val writer = ClassWriter(ClassWriter.COMPUTE_MAXS)
        writer.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, "Probe", null, "java/lang/Object", null)
        val method = writer.visitMethod(
            Opcodes.ACC_PUBLIC or Opcodes.ACC_STATIC,
            "run",
            "(Z)Ljava/lang/String;",
            null,
            null,
        )
        val unsupported = Label()
        method.visitCode()
        method.visitVarInsn(Opcodes.ILOAD, 0)
        method.visitJumpInsn(Opcodes.IFEQ, unsupported)
        method.visitFieldInsn(Opcodes.GETSTATIC, type, "Adults", "L$type;")
        method.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/lang/Enum", "name", "()Ljava/lang/String;", false)
        method.visitInsn(Opcodes.ARETURN)
        method.visitLabel(unsupported)
        method.visitFrame(Opcodes.F_SAME, 0, null, 0, null)
        method.visitLdcInsn("unsupported")
        method.visitInsn(Opcodes.ARETURN)
        method.visitMaxs(0, 0)
        method.visitEnd()
        writer.visitEnd()

        val jar = File(tempDir, "probe.jar")
        ZipOutputStream(jar.outputStream()).use {
            it.putNextEntry(ZipEntry("Probe.class"))
            it.write(writer.toByteArray())
            it.closeEntry()
        }
        return ChildFirstUrlClassLoader(arrayOf(jar.toURI().toURL()), javaClass.classLoader).use { loader ->
            try {
                Class.forName("Probe", true, loader)
                    .getMethod("run", Boolean::class.javaPrimitiveType)
                    .invoke(null, false) as String
            } catch (e: InvocationTargetException) {
                throw e.targetException
            }
        }
    }
}
