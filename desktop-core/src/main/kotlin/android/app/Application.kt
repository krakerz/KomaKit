@file:Suppress("unused")

package android.app

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.os.IBinder

open class Application : ContextWrapper(null) {
    open fun onCreate() {}

    fun attachForDesktop(base: Context) {
        attachBaseContext(base)
    }
}

abstract class Service : ContextWrapper(null) {
    open fun onCreate() {}
    open fun onDestroy() {}
    abstract fun onBind(intent: Intent?): IBinder?
    open fun onUnbind(intent: Intent?): Boolean = false

    fun attachForDesktop(base: Context) {
        attachBaseContext(base)
    }
}
