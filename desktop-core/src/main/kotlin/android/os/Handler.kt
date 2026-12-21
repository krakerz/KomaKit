@file:Suppress("unused")

package android.os

import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

class Looper private constructor(val thread: Thread) {
    companion object {
        private val mainLooper = Looper(Thread.currentThread())
        private val localLooper = ThreadLocal<Looper>()

        @JvmStatic
        fun getMainLooper(): Looper = mainLooper

        @JvmStatic
        fun myLooper(): Looper? = localLooper.get() ?: if (Thread.currentThread() === mainLooper.thread) mainLooper else null

        @JvmStatic
        fun prepare() {
            if (localLooper.get() == null) {
                localLooper.set(Looper(Thread.currentThread()))
            }
        }

        @JvmStatic
        fun loop() {
            // No-op on desktop compat; handlers run on executor threads.
        }
    }
}

open class Handler @JvmOverloads constructor(
    val looper: Looper = Looper.getMainLooper(),
) {
    companion object {
        private val executor: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "komakit-compat-handler").apply { isDaemon = true }
        }
    }

    fun post(r: Runnable): Boolean {
        executor.execute(r)
        return true
    }

    fun postDelayed(r: Runnable, delayMillis: Long): Boolean {
        executor.schedule(r, delayMillis.coerceAtLeast(0L), TimeUnit.MILLISECONDS)
        return true
    }

    fun removeCallbacks(r: Runnable) {
        // Best-effort no-op for desktop compat.
    }

    fun removeCallbacksAndMessages(token: Any?) {
        // Best-effort no-op for desktop compat.
    }
}
