package rie_zel.komakit.desktop.apk

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Opcodes
import java.io.File
import java.net.URLClassLoader
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class R8ConstructorRepairTest {
    @TempDir
    lateinit var tmp: File

    private fun emptyClass(name: String, superName: String, body: (ClassWriter) -> Unit = {}): ByteArray {
        val cw = ClassWriter(ClassWriter.COMPUTE_MAXS)
        cw.visit(Opcodes.V17, Opcodes.ACC_PUBLIC, name, null, superName, null)
        body(cw)
        cw.visitEnd()
        return cw.toByteArray()
    }

    private fun repaired(classes: Map<String, ByteArray>): URLClassLoader {
        val input = File(tmp, "flow-in.jar")
        ZipOutputStream(input.outputStream()).use { z ->
            for ((name, bytes) in classes) {
                z.putNextEntry(ZipEntry("$name.class"))
                z.write(bytes)
                z.closeEntry()
            }
        }
        val out = File(tmp, "flow-out.jar")
        R8ConstructorRepair.repairJar(input, out)
        return URLClassLoader(arrayOf(out.toURI().toURL()), null)
    }

    /** `t = new Err; msg = new StringBuilder("boom").toString(); t.RuntimeException.<init>(msg, null)`. */
    @Test
    fun argumentsBuiltAfterTheNewDoNotHideItsType() {
        val maker = emptyClass("t/Maker", "java/lang/Object") { cw ->
            val m = cw.visitMethod(Opcodes.ACC_PUBLIC or Opcodes.ACC_STATIC, "make", "()Ljava/lang/Object;", null, null)
            m.visitCode()
            m.visitTypeInsn(Opcodes.NEW, "t/Err")
            m.visitVarInsn(Opcodes.ASTORE, 0)
            m.visitTypeInsn(Opcodes.NEW, "java/lang/StringBuilder")
            m.visitVarInsn(Opcodes.ASTORE, 1)
            m.visitVarInsn(Opcodes.ALOAD, 1)
            m.visitLdcInsn("boom")
            m.visitMethodInsn(Opcodes.INVOKESPECIAL, "java/lang/StringBuilder", "<init>", "(Ljava/lang/String;)V", false)
            m.visitVarInsn(Opcodes.ALOAD, 1)
            m.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/lang/StringBuilder", "toString", "()Ljava/lang/String;", false)
            m.visitVarInsn(Opcodes.ASTORE, 2)
            m.visitVarInsn(Opcodes.ALOAD, 0)
            m.visitVarInsn(Opcodes.ALOAD, 2)
            m.visitInsn(Opcodes.ACONST_NULL)
            m.visitMethodInsn(Opcodes.INVOKESPECIAL, "java/lang/RuntimeException", "<init>", ERR_INIT, false)
            m.visitVarInsn(Opcodes.ALOAD, 0)
            m.visitInsn(Opcodes.ARETURN)
            m.visitMaxs(0, 0)
            m.visitEnd()
        }
        val classes = mapOf("t/Err" to emptyClass("t/Err", "java/lang/RuntimeException"), "t/Maker" to maker)

        repaired(classes).use { loader ->
            val err = loader.loadClass("t.Maker").getMethod("make").invoke(null) as RuntimeException
            assertEquals("t.Err", err.javaClass.name)
            assertEquals("boom", err.message)
        }
    }

    /** `Sub extends Mid extends RuntimeException`, Mid without a constructor, Sub calling RuntimeException's. */
    @Test
    fun constructorCallingItsGrandparentWithArgumentsGoesThroughTheParent() {
        val sub = emptyClass("t/Sub", "t/Mid") { cw ->
            val m = cw.visitMethod(Opcodes.ACC_PUBLIC, "<init>", ERR_INIT, null, null)
            m.visitCode()
            m.visitVarInsn(Opcodes.ALOAD, 0)
            m.visitVarInsn(Opcodes.ALOAD, 1)
            m.visitVarInsn(Opcodes.ALOAD, 2)
            m.visitMethodInsn(Opcodes.INVOKESPECIAL, "java/lang/RuntimeException", "<init>", ERR_INIT, false)
            m.visitInsn(Opcodes.RETURN)
            m.visitMaxs(0, 0)
            m.visitEnd()
        }
        val classes = mapOf("t/Mid" to emptyClass("t/Mid", "java/lang/RuntimeException"), "t/Sub" to sub)

        repaired(classes).use { loader ->
            val ctor = loader.loadClass("t.Sub").getConstructor(String::class.java, Throwable::class.java)
            assertEquals("boom", (ctor.newInstance("boom", null) as RuntimeException).message)
        }
    }

    private companion object {
        const val ERR_INIT = "(Ljava/lang/String;Ljava/lang/Throwable;)V"
    }

    /** dex2jar writes this call as if Comparator were a class, which the JVM refuses when the call runs. */
    @Test
    fun staticCallsIntoInterfacesAreMarked() {
        val caller = emptyClass("t/Caller", "java/lang/Object") { cw ->
            cw.visitMethod(Opcodes.ACC_PUBLIC or Opcodes.ACC_STATIC, "order", "()Ljava/lang/Object;", null, null).apply {
                visitCode()
                visitMethodInsn(Opcodes.INVOKESTATIC, "java/util/Comparator", "naturalOrder", "()Ljava/util/Comparator;", false)
                visitInsn(Opcodes.ARETURN)
                visitMaxs(1, 0)
                visitEnd()
            }
        }
        repaired(mapOf("t/Caller" to caller)).use {
            assertTrue(it.loadClass("t.Caller").getMethod("order").invoke(null) is Comparator<*>)
        }
    }
}
