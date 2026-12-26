package rie_zel.komakit.desktop.apk

import com.googlecode.d2j.DexLabel
import com.googlecode.d2j.Method
import com.googlecode.d2j.dex.Dex2jar
import com.googlecode.d2j.reader.BaseDexFileReader
import com.googlecode.d2j.reader.Op
import com.googlecode.d2j.visitors.DexCodeVisitor
import com.googlecode.d2j.visitors.DexFileVisitor
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.File
import java.net.URLClassLoader

private const val OBJECT = "Ljava/lang/Object;"
private const val STRING = "Ljava/lang/String;"

class InitOwnerFixingReaderTest {
    @TempDir
    lateinit var tmp: File

    /** Replays a class tree: there is no DEX writer on this classpath. */
    private class FakeDex(private val replay: (DexFileVisitor) -> Unit) : BaseDexFileReader {
        override fun getDexVersion() = 35
        override fun getClassNames() = emptyList<String>()
        override fun accept(visitor: DexFileVisitor) = replay(visitor)
        override fun accept(visitor: DexFileVisitor, config: Int) = replay(visitor)
        override fun accept(visitor: DexFileVisitor, classIndex: Int, config: Int) = replay(visitor)
    }

    /** Converts [classes] (name to superclass, all without a constructor) and runs a method with the body [code]. */
    private fun make(classes: Map<String, String>, code: DexCodeVisitor.() -> Unit): Any {
        val dex = FakeDex { dex ->
            for ((name, superName) in classes) dex.visit(1, name, superName, null).visitEnd()
            val maker = dex.visit(1, "Lt/Maker;", OBJECT, null)
            val body = maker.visitMethod(9, Method("Lt/Maker;", "make", emptyArray(), OBJECT)).visitCode()
            body.visitRegister(4)
            body.code()
            body.visitEnd()
        }
        val reader = InitOwnerFixingReader(dex)
        val raw = File(tmp, "raw.jar")
        val out = File(tmp, "out.jar")
        Dex2jar.from(reader).dontSanitizeNames(true).to(raw.toPath())
        R8ConstructorRepair.repairJar(raw, out, reader.forwardInits)
        return URLClassLoader(arrayOf(out.toURI().toURL()), null).use { it.loadClass("t.Maker").getMethod("make").invoke(null) }
    }

    private fun DexCodeVisitor.new(register: Int, type: String) = visitTypeStmt(Op.NEW_INSTANCE, register, -1, type)

    private fun DexCodeVisitor.init(owner: String, params: Array<String>, vararg registers: Int) =
        visitMethodStmt(Op.INVOKE_DIRECT, registers, Method(owner, "<init>", params, "V"))

    @Test
    fun `an object moved to another register keeps its class`() {
        val made = make(mapOf("Lt/Err;" to "Ljava/lang/RuntimeException;")) {
            new(0, "Ljava/lang/Exception;")
            new(1, "Lt/Err;")
            visitConstStmt(Op.CONST_STRING, 3, "boom")
            visitStmt2R(Op.MOVE_OBJECT, 2, 1)
            init("Ljava/lang/RuntimeException;", arrayOf(STRING), 2, 3)
            // Register 1 now holds the other object.
            visitStmt2R(Op.MOVE_OBJECT, 1, 0)
            init("Ljava/lang/Exception;", arrayOf(STRING, "Ljava/lang/Throwable;"), 1, 3, 2)
            visitStmt1R(Op.RETURN_OBJECT, 1)
        } as Exception
        assertEquals("java.lang.Exception t.Err", "${made.javaClass.name} ${made.cause?.javaClass?.name}")
    }

    @Test
    fun `a path that leaves may reuse the register`() {
        val made = make(mapOf("Lt/Err;" to "Ljava/lang/RuntimeException;")) {
            val ahead = DexLabel()
            new(0, "Lt/Err;")
            visitConstStmt(Op.CONST_4, 1, 1)
            visitJumpStmt(Op.IF_NEZ, 1, -1, ahead)
            new(0, "Ljava/lang/Exception;")
            init("Ljava/lang/Exception;", emptyArray(), 0)
            visitStmt1R(Op.RETURN_OBJECT, 0)
            visitLabel(ahead)
            init("Ljava/lang/RuntimeException;", emptyArray(), 0)
            visitStmt1R(Op.RETURN_OBJECT, 0)
        }
        assertEquals("t.Err", made.javaClass.name)
    }

    @Test
    fun `constructors are added along the superclasses`() {
        val made = make(mapOf("Lt/Mid;" to OBJECT, "Lt/Sub;" to "Lt/Mid;")) {
            new(0, "Lt/Sub;")
            init(OBJECT, emptyArray(), 0)
            visitStmt1R(Op.RETURN_OBJECT, 0)
        }
        assertEquals("t.Sub", made.javaClass.name)
    }
}
