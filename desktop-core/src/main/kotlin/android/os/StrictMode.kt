@file:Suppress("unused")

package android.os

object StrictMode {
    class ThreadPolicy
    class VmPolicy

    @JvmStatic fun allowThreadDiskReads(): ThreadPolicy = ThreadPolicy()

    @JvmStatic fun allowThreadDiskWrites(): ThreadPolicy = ThreadPolicy()

    @JvmStatic fun setThreadPolicy(policy: ThreadPolicy?) {}

    @JvmStatic fun setVmPolicy(policy: VmPolicy?) {}

    @JvmStatic fun noteSlowCall(name: String?) {}
}
