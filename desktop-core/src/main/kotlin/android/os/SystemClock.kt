@file:Suppress("unused", "FunctionName")

package android.os

object SystemClock {
    private val bootTimeNanos = System.nanoTime()

    @JvmStatic
    fun elapsedRealtime(): Long = (System.nanoTime() - bootTimeNanos) / 1_000_000L

    @JvmStatic
    fun elapsedRealtimeNanos(): Long = System.nanoTime() - bootTimeNanos

    @JvmStatic
    fun uptimeMillis(): Long = elapsedRealtime()

    @JvmStatic
    fun currentThreadTimeMillis(): Long = System.currentTimeMillis()

    @JvmStatic
    fun sleep(ms: Long) {
        Thread.sleep(ms)
    }
}
