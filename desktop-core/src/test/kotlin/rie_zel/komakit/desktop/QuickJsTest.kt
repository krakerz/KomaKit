package rie_zel.komakit.desktop

import app.cash.quickjs.QuickJs
import app.cash.quickjs.QuickJsException
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test
import rie_zel.komakit.desktop.extension.ChildFirstUrlClassLoader

class QuickJsTest {
    @Test
    fun `evaluates string int boolean and array results`() {
        QuickJs.create().use { qjs ->
            assertEquals("hello world", qjs.evaluate("'hello ' + 'world'"))
            assertEquals(42, qjs.evaluate("40 + 2"))
            assertEquals(true, qjs.evaluate("3 > 2"))
            val arr = qjs.evaluate("[1, 2, 3]") as Array<*>
            assertArrayEquals(arrayOf(1, 2, 3), arr)
        }
    }

    @Test
    fun `script error throws QuickJsException`() {
        QuickJs.create().use { qjs ->
            assertThrows(QuickJsException::class.java) {
                qjs.evaluate("throw new Error('boom')", "test.js")
            }
        }
    }

    @Test
    fun `compile and execute bytecode`() {
        QuickJs.create().use { qjs ->
            val bytecode = qjs.compile("6 * 7", "mul.js")
            assertEquals(42, qjs.execute(bytecode))
        }
    }

    @Test
    fun `child first classloader delegates quickjs to parent`() {
        val loader = ChildFirstUrlClassLoader(emptyArray(), QuickJs::class.java.classLoader)
        val loaded = loader.loadClass("app.cash.quickjs.QuickJs")
        assertSame(QuickJs::class.java, loaded)
    }
}
