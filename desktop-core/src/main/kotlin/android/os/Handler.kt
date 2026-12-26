@file:Suppress("unused")

package android.os

import java.util.concurrent.CountDownLatch
import java.util.concurrent.DelayQueue
import java.util.concurrent.Delayed
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

class Looper private constructor(val thread: Thread) {
    private val queue = DelayQueue<Task>()
    private var quitting = false

    fun quit() = stop(dropPending = true)

    fun quitSafely() = stop(dropPending = false)

    internal fun enqueue(handler: Handler, runnable: Runnable, delayMillis: Long): Boolean = synchronized(queue) {
        !quitting && queue.add(Task(handler, runnable, delayMillis))
    }

    internal fun remove(handler: Handler, runnable: Runnable?) {
        queue.removeIf { it.handler === handler && (runnable == null || it.runnable === runnable) }
    }

    private fun stop(dropPending: Boolean) {
        check(this !== mainLooper) { "Main thread not allowed to quit." }
        synchronized(queue) {
            if (quitting) return
            quitting = true
            if (dropPending) queue.clear()
            queue.add(Task(handler = null, runnable = null, delayMillis = 0L))
        }
    }

    private fun runTasks() {
        while (true) {
            try {
                val runnable = queue.take().runnable ?: return
                runnable.run()
            } catch (e: Throwable) {
                // Also reached when a runnable leaves the thread interrupted: take() throws once and clears the flag.
                e.printStackTrace()
            }
        }
    }

    /** A null [runnable] ends the loop. */
    private class Task(val handler: Handler?, val runnable: Runnable?, delayMillis: Long) : Delayed {
        private val dueNanos = System.nanoTime() +
            TimeUnit.MILLISECONDS.toNanos(delayMillis).coerceIn(0L, Long.MAX_VALUE / 2)
        private val sequence = nextSequence.getAndIncrement()

        override fun getDelay(unit: TimeUnit): Long = unit.convert(dueNanos - System.nanoTime(), TimeUnit.NANOSECONDS)

        override fun compareTo(other: Delayed): Int {
            other as Task
            // nanoTime values may only be compared by their difference.
            val byTime = (dueNanos - other.dueNanos).compareTo(0L)
            return if (byTime != 0) byTime else sequence.compareTo(other.sequence)
        }
    }

    companion object {
        private val nextSequence = AtomicLong()
        private val localLooper = ThreadLocal<Looper>()
        private val mainLooper = startMainLooper()

        private fun startMainLooper(): Looper {
            lateinit var looper: Looper
            val thread = Thread({
                localLooper.set(looper)
                looper.runTasks()
            }, "komakit-compat-handler")
            thread.isDaemon = true
            looper = Looper(thread)
            thread.start()
            return looper
        }

        @JvmStatic
        fun getMainLooper(): Looper = mainLooper

        @JvmStatic
        fun myLooper(): Looper? = localLooper.get()

        @JvmStatic
        fun prepare() {
            if (localLooper.get() == null) {
                localLooper.set(Looper(Thread.currentThread()))
            }
        }

        @JvmStatic
        fun loop() {
            val looper = checkNotNull(myLooper()) { "No Looper; Looper.prepare() wasn't called on this thread." }
            looper.runTasks()
        }
    }
}

open class Handler @JvmOverloads constructor(
    val looper: Looper = Looper.getMainLooper(),
) {
    fun post(r: Runnable): Boolean = looper.enqueue(this, r, 0L)

    fun postDelayed(r: Runnable, delayMillis: Long): Boolean = looper.enqueue(this, r, delayMillis)

    fun removeCallbacks(r: Runnable) {
        looper.remove(this, r)
    }

    fun removeCallbacksAndMessages(token: Any?) {
        // Nothing can be posted with a token here, so a non-null one matches nothing.
        if (token == null) looper.remove(this, null)
    }
}

open class HandlerThread(name: String) : Thread(name) {
    private val ready = CountDownLatch(1)

    @Volatile
    private var looper: Looper? = null

    init {
        isDaemon = true
    }

    override fun run() {
        Looper.prepare()
        looper = Looper.myLooper()
        ready.countDown()
        Looper.loop()
    }

    /** Waits until a started thread has its looper; null when the thread isn't running. */
    open fun getLooper(): Looper? {
        if (!isAlive) return null
        ready.await()
        return looper
    }

    open fun quitSafely(): Boolean {
        val current = getLooper() ?: return false
        current.quitSafely()
        return true
    }
}
