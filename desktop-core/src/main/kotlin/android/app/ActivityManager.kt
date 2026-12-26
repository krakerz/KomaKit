@file:Suppress("unused")

package android.app

open class ActivityManager {
    open class MemoryInfo {
        @JvmField var totalMem: Long = Runtime.getRuntime().maxMemory()
    }

    open fun getMemoryInfo(outInfo: MemoryInfo) {
        outInfo.totalMem = Runtime.getRuntime().maxMemory()
    }
}
