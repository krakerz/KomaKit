@file:Suppress("unused")

package android.app

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.os.Bundle
import android.os.IBinder
import java.util.concurrent.CopyOnWriteArrayList

open class Application : ContextWrapper(null) {
    private val lifecycleCallbacks = CopyOnWriteArrayList<ActivityLifecycleCallbacks>()

    open fun onCreate() {}

    open fun registerActivityLifecycleCallbacks(callback: ActivityLifecycleCallbacks) {
        lifecycleCallbacks.add(callback)
    }

    open fun unregisterActivityLifecycleCallbacks(callback: ActivityLifecycleCallbacks) {
        lifecycleCallbacks.remove(callback)
    }

    fun attachForDesktop(base: Context) {
        attachBaseContext(base)
    }

    interface ActivityLifecycleCallbacks {
        fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?)
        fun onActivityStarted(activity: Activity)
        fun onActivityResumed(activity: Activity)
        fun onActivityPaused(activity: Activity)
        fun onActivityStopped(activity: Activity)
        fun onActivitySaveInstanceState(activity: Activity, outState: Bundle)
        fun onActivityDestroyed(activity: Activity)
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
