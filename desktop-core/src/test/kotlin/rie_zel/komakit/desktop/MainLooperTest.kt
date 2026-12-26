package rie_zel.komakit.desktop

import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.android.AndroidDispatcherFactory
import kotlinx.coroutines.delay
import kotlinx.coroutines.internal.MainDispatcherFactory
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotSame
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.Timeout
import rie_zel.komakit.desktop.compat.MainLooperDispatcher
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.PrintStream
import java.net.URLClassLoader
import java.util.Collections
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@Timeout(20)
class MainLooperTest {

    private val handler = Handler(Looper.getMainLooper())

    private fun <T> Handler.call(block: () -> T): T {
        val result = CompletableFuture<T>()
        assertTrue(post { runCatching(block).fold(result::complete, result::completeExceptionally) })
        return result.get(5, TimeUnit.SECONDS)
    }

    @Test
    fun `a handler runs on the main looper's thread`() {
        val main = Looper.getMainLooper()

        assertSame(main, handler.call { Looper.myLooper() })
        assertSame(main.thread, handler.call { Thread.currentThread() })
        assertSame(main.thread, Handler().call { Thread.currentThread() })
        assertTrue(main.thread.isDaemon)
        assertNull(Looper.myLooper())
    }

    @Test
    fun `runnables run in the order of their due time, then of posting`() {
        val order = Collections.synchronizedList(mutableListOf<Int>())
        val done = CountDownLatch(1)

        handler.call {
            handler.postDelayed({ order.add(101) }, 100)
            handler.postDelayed({ order.add(100) }, 50)
            handler.postDelayed({ done.countDown() }, 150)
            handler.postDelayed({ order.add(-1) }, Long.MAX_VALUE)
            repeat(100) { i -> handler.post { order.add(i) } }
        }

        assertTrue(done.await(5, TimeUnit.SECONDS))
        assertEquals((0..101).toList(), order.toList())
        handler.removeCallbacksAndMessages(null)
    }

    @Test
    fun `removeCallbacks drops only this handler's pending runnable`() {
        val ran = Collections.synchronizedList(mutableListOf<String>())
        val other = Handler(Looper.getMainLooper())
        val shared = Runnable { ran.add("shared") }
        val kept = Runnable { ran.add("kept") }

        handler.postDelayed(shared, 100)
        handler.postDelayed(shared, 100)
        handler.postDelayed(kept, 100)
        other.postDelayed(shared, 100)
        handler.removeCallbacks(shared)

        Thread.sleep(300)
        handler.call {}
        assertEquals(listOf("kept", "shared"), ran.toList())
    }

    @Test
    fun `removeCallbacksAndMessages drops all of this handler's runnables`() {
        val ran = Collections.synchronizedList(mutableListOf<String>())
        val other = Handler(Looper.getMainLooper())

        repeat(3) { handler.postDelayed({ ran.add("mine") }, 100) }
        other.postDelayed({ ran.add("other") }, 100)
        handler.removeCallbacksAndMessages(null)

        Thread.sleep(300)
        handler.call {}
        assertEquals(listOf("other"), ran.toList())
    }

    @Test
    fun `a throwing or interrupting runnable goes to stderr and leaves the thread alive`() {
        val thread = Looper.getMainLooper().thread
        val out = ByteArrayOutputStream()
        val err = ByteArrayOutputStream()
        val (oldOut, oldErr) = System.out to System.err
        try {
            System.setOut(PrintStream(out, true))
            System.setErr(PrintStream(err, true))
            handler.post { error("posted failure") }
            handler.post { Thread.currentThread().interrupt() }
            assertSame(thread, handler.call { Thread.currentThread() })
        } finally {
            System.setOut(oldOut)
            System.setErr(oldErr)
        }

        assertTrue(thread.isAlive)
        assertTrue(err.toString().contains("posted failure"), err.toString())
        assertFalse(out.toString().contains("posted failure"), out.toString())
    }

    @Test
    fun `HandlerThread has its own thread and looper until it quits`() {
        val thread = HandlerThread("worker")
        assertNull(thread.getLooper())
        thread.start()

        val looper = thread.getLooper()!!
        val worker = Handler(looper)
        assertNotSame(Looper.getMainLooper(), looper)
        assertSame(thread, looper.thread)
        assertSame(thread, worker.call { Thread.currentThread() })
        assertSame(looper, worker.call { Looper.myLooper() })

        val ran = Collections.synchronizedList(mutableListOf<String>())
        worker.call {
            worker.post { ran.add("due") }
            worker.postDelayed({ ran.add("later") }, 60_000)
            thread.quitSafely()
        }
        thread.join(5_000)
        assertFalse(thread.isAlive)
        assertEquals(listOf("due"), ran.toList())
        assertFalse(worker.post {})
        assertNull(thread.getLooper())
    }

    @OptIn(InternalCoroutinesApi::class)
    @Test
    fun `kotlinx-coroutines loads the factory by its class name`() {
        val name = "kotlinx.coroutines.android.AndroidDispatcherFactory"
        val factory = Class.forName(name).getConstructor().newInstance() as MainDispatcherFactory

        assertEquals(name, AndroidDispatcherFactory::class.java.name)
        assertSame(MainLooperDispatcher, factory.createDispatcher(listOf(factory)))

        // kotlinx-coroutines-test wraps the main dispatcher here, so look at it without that jar, as in the real program.
        val classpath = System.getProperty("java.class.path").split(File.pathSeparator)
            .filterNot { "kotlinx-coroutines-test" in it }
            .map { File(it).toURI().toURL() }
        val loader = URLClassLoader(classpath.toTypedArray(), ClassLoader.getPlatformClassLoader())
        val main = Class.forName("kotlinx.coroutines.Dispatchers", true, loader).getMethod("getMain").invoke(null)
        assertEquals(MainLooperDispatcher::class.java.name, main.javaClass.name)
        assertSame(loader, main.javaClass.classLoader)
        // Nothing but the class name leads there: no service file names a factory.
        assertNull(loader.getResource("META-INF/services/kotlinx.coroutines.internal.MainDispatcherFactory"))
    }

    @Test
    fun `Dispatchers Main runs on the main looper`() {
        val main = Looper.getMainLooper()
        runBlocking {
            assertSame(main, withContext(Dispatchers.Main) { Looper.myLooper() })
            assertSame(main, withContext(Dispatchers.Main.immediate) { Looper.myLooper() })
            assertSame(
                main,
                withContext(Dispatchers.Main) {
                    delay(20)
                    Looper.myLooper()
                },
            )
            assertNull(Looper.myLooper())
        }
        assertSame(main, runBlocking(Dispatchers.IO) { withContext(Dispatchers.Main) { Looper.myLooper() } })
    }

    @Test
    fun `withTimeoutOrNull works on Dispatchers Main`() {
        val start = System.nanoTime()
        val result = runBlocking {
            withContext(Dispatchers.Main) {
                withTimeoutOrNull(200) {
                    delay(10_000)
                    "finished"
                }
            }
        }

        assertNull(result)
        assertTrue(TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - start) in 190..5_000)
    }

    @Test
    fun `immediate runs in place on the looper thread, Main posts`() {
        val order = Collections.synchronizedList(mutableListOf<String>())
        runBlocking {
            withContext(Dispatchers.Main) {
                launch(Dispatchers.Main) { order.add("posted") }
                launch(Dispatchers.Main.immediate) { order.add("immediate") }
                order.add("caller")
            }
        }

        assertEquals(listOf("immediate", "caller", "posted"), order.toList())
    }
}
