package rie_zel.komakit.desktop

import app.cash.quickjs.QuickJs
import app.cash.quickjs.QuickJsException
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import java.io.ByteArrayOutputStream
import java.io.PrintStream

/** The behaviour of the Android library that extensions rely on, beyond [QuickJsTest]. */
class QuickJsApiTest {
    interface Source {
        fun getValue(): String?
        fun add(a: Int, b: Double): Double
        fun fail(reason: String): String
        fun count(vararg items: String): Int
        fun echo(value: Any?): Any?
    }

    interface Script {
        fun upper(text: String): String
        fun double(number: Int): Int
        fun names(ids: IntArray): Array<String>
        fun fail(): String
        fun wrongType(): String
    }

    private class FakeSource(private val value: String? = "v") : Source {
        val failure = IllegalStateException("from Java")
        override fun getValue() = value
        override fun add(a: Int, b: Double) = a + b
        override fun fail(reason: String): String = throw failure
        override fun count(vararg items: String) = items.size
        override fun echo(value: Any?) = value
    }

    /** Returns Unit on purpose: JUnit silently skips a test method that returns a value. */
    private fun js(block: (QuickJs) -> Unit) = QuickJs.create().use(block)

    @Test
    fun `numbers keep the engine's int and double split`() = js { js ->
        assertEquals(2, js.evaluate("4 / 2"))
        assertEquals(1.0, js.evaluate("0.5 + 0.5"))
        assertEquals(-0.0, js.evaluate("-0"))
        assertEquals(Int.MAX_VALUE, js.evaluate("2147483647"))
        assertEquals(2147483648.0, js.evaluate("2147483648"))
        assertEquals(Double.NaN, js.evaluate("NaN"))
    }

    @Test
    fun `values without a Java counterpart become null`() = js { js ->
        val scripts = listOf(
            "null", "undefined", "({a: 1})", "(function () {})", "(class {})", "Symbol('x')", "10n",
            "globalThis", "Promise.resolve(7)", "new Map([[1, 2]])", "new Uint8Array(3)", "new Error('e')",
        )
        scripts.forEach { assertNull(js.evaluate(it), it) }
    }

    @Test
    fun `arrays convert deeply and reject objects`() = js { js ->
        val array = js.evaluate("[1, 2.5, 'é😀', null, undefined, true, [1]]") as Array<*>
        assertArrayEquals(arrayOf(1, 2.5, "é😀", null, null, true, arrayOf<Any?>(1)), array)
        val error = assertThrows<QuickJsException> { js.evaluate("[{}]") }
        assertEquals("Cannot marshal value [object Object] to Java", error.message)
    }

    @Test
    fun `endless arrays and recursion fail without taking the JVM down`() = js { js ->
        assertThrows<QuickJsException> { js.evaluate("var c = []; c.push(c); c") }
        assertThrows<QuickJsException> { js.evaluate("var n = []; for (var i = 0; i < 300000; i++) n = [n]; n") }
        assertThrows<QuickJsException> { js.evaluate("var h = []; h.length = 2000000000; h") }
        val error = assertThrows<QuickJsException> { js.evaluate("(function f(n) { return f(n + 1) + 1 })(0)") }
        assertEquals("stack overflow", error.message)
    }

    @Test
    fun `the result is that of the last expression`() = js { js ->
        assertEquals(6, js.evaluate("var x = 5; x + 1; var y = 2;"))
        assertEquals(7, js.evaluate("7 // comment"))
        assertEquals(false, js.evaluate("'then' in {}"))
    }

    @Test
    fun `const let and class survive between calls`() = js { js ->
        js.evaluate("const A = 1; let B = 2; class C { three() { return 3 } }")
        assertEquals(6, js.evaluate("A + B + new C().three()"))
        assertThrows<QuickJsException> { js.evaluate("A = 2") }
    }

    @Test
    fun `a large library is loaded in one call and used in the next`() = js { js ->
        val library = buildString {
            append("(() => { class Base { name() { return 'base' } }\n")
            var i = 0
            while (length < 1_000_000) {
                append("class K$i extends Base { #n = $i; get n() { return this.#n ?? 0 } ")
                append("run(a, ...rest) { const { x = 1 } = a ?? {}; return `\${x + this.n}\${rest.length}` } }\n")
                i++
            }
            append("globalThis.last = K${i - 1}; })();\nconst a = globalThis.last, b = 2;\n")
            append("const Deobfuscator = class { deobfuscateSource(s) { return s.split('').reverse().join('') } }, ")
            append("Transformer = b;")
        }
        js.evaluate(library)
        js.set("source", Source::class.java, FakeSource("olleh"))
        assertEquals("hello", js.evaluate("new Deobfuscator().deobfuscateSource(source.getValue())"))
        assertEquals("function2", js.evaluate("typeof a + Transformer"))
    }

    @Test
    fun `bound objects convert arguments and results`() = js { js ->
        js.set("source", Source::class.java, FakeSource(null))
        assertNull(js.evaluate("source.getValue()"))
        assertEquals(3.5, js.evaluate("source.add(1, 2.5)"))
        assertEquals(3, js.evaluate("source.count('a', 'b', 'c')"))
        assertEquals("a\"\\\n\u2028é", js.evaluate("source.echo('a\\\"\\\\\\n\\u2028é')"))
        assertThrows<IllegalArgumentException> { js.evaluate("source.add(1.5, 2)") }
        val error = assertThrows<QuickJsException> { js.evaluate("source.add(1)") }
        assertEquals("Wrong number of arguments", error.message)
        assertThrows<IllegalArgumentException> { js.set("source", Source::class.java, FakeSource()) }
        assertThrows<UnsupportedOperationException> { js.set("s", FakeSource::class.java, FakeSource()) }
    }

    @Test
    fun `an exception from a bound method reaches the caller`() = js { js ->
        val source = FakeSource()
        js.set("source", Source::class.java, source)
        js.evaluate("function go() { source.fail('x') }")
        val thrown = assertThrows<IllegalStateException> { js.evaluate("go()") }
        assertSame(source.failure, thrown)
        assertTrue(thrown.stackTrace.any { it.className == "JavaScript" && it.methodName == "go" })
        assertEquals("Java Exception", js.evaluate("try { source.fail('x') } catch (e) { e.message }"))
        assertThrows<QuickJsException> { js.evaluate("missing()") }
    }

    @Test
    fun `get calls a JavaScript object through an interface`() = js { js ->
        js.evaluate(
            """
            var script = {
              mark: '!', upper(t) { return t.toUpperCase() + this.mark }, double(n) { return n * 2 },
              names(ids) { return ids.map(i => 'n' + i) }, fail() { throw new Error('inner') },
              wrongType() { return 5 },
            }
            """.trimIndent(),
        )
        val script = js.get("script", Script::class.java)
        assertEquals("É\"X!", script.upper("é\"x"))
        assertEquals(42, script.double(21))
        assertArrayEquals(arrayOf("n1", "n2"), script.names(intArrayOf(1, 2)))
        assertEquals("inner", assertThrows<QuickJsException> { script.fail() }.message)
        assertThrows<IllegalArgumentException> { script.wrongType() }
        assertThrows<IllegalArgumentException> { js.get("missing", Script::class.java) }
        assertThrows<QuickJsException> { js.get("script", Source::class.java) }
    }

    @Test
    fun `errors carry the message and the JavaScript stack`() = js { js ->
        val script = "function inner() { throw new TypeError('boom') }\nfunction outer() { inner() }\nouter()"
        val error = assertThrows<QuickJsException> { js.evaluate(script, "test.js") }
        assertEquals("boom", error.message)
        assertEquals("JavaScript.inner(test.js:1)", error.stackTrace[0].toString())
        assertEquals("JavaScript.outer(test.js:2)", error.stackTrace[1].toString())
        assertTrue(error.stackTrace.any { it.methodName.startsWith("errors carry") })
        assertThrows<QuickJsException> { js.evaluate("var x = ;") }
        assertThrows<QuickJsException> { js.compile("var x = ;", "test.js") }
        assertEquals("2", assertThrows<QuickJsException> { js.evaluate("throw 2") }.message)
    }

    @Test
    fun `bytecode runs in another engine`() = js { js ->
        val bytecode = QuickJs.create().use { it.compile("const SIX = 6; SIX * 7", "mul.js") }
        assertEquals(42, js.execute(bytecode))
        assertEquals(6, js.evaluate("SIX"))
    }

    @Test
    fun `engines are separate and usable from any thread`() = js { js ->
        js.evaluate("const A = 1")
        js { other -> assertEquals("undefined", other.evaluate("typeof A")) }
        val results = java.util.concurrent.ConcurrentHashMap<Int, Any?>()
        val threads = List(8) { i -> Thread { results[i] = js.evaluate("A + $i") } }
        threads.forEach(Thread::start)
        threads.forEach(Thread::join)
        assertEquals((0..7).associateWith { it + 1 }, results.toMap())
    }

    @Test
    fun `interrupting the caller stops an endless script`() = js { js ->
        var error: Throwable? = null
        val caller = Thread { error = runCatching { js.evaluate("while (true) {}") }.exceptionOrNull() }
        caller.start()
        Thread.sleep(200)
        caller.interrupt()
        caller.join(5_000)
        assertTrue(error is QuickJsException, "$error")
        assertEquals(2, js.evaluate("1 + 1"))
    }

    @Test
    fun `a script that eats memory fails`() = js { js ->
        val script = "var z = []; while (true) z.push(new Array(1000).fill(1.5))"
        assertEquals("out of memory", assertThrows<QuickJsException> { js.evaluate(script) }.message)
    }

    @Test
    fun `a closed engine refuses work`() {
        val js = QuickJs.create()
        js.close()
        js.close()
        assertThrows<IllegalStateException> { js.evaluate("1") }
    }

    @Test
    fun `nothing is printed to stdout`() {
        val stdout = System.out
        val captured = ByteArrayOutputStream()
        System.setOut(PrintStream(captured, true))
        try {
            js { js -> js.evaluate("typeof print + typeof console") }
        } finally {
            System.setOut(stdout)
        }
        assertEquals(0, captured.size())
    }
}
