package rie_zel.komakit.desktop.compat

import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.MainCoroutineDispatcher
import kotlinx.coroutines.Runnable
import kotlin.coroutines.CoroutineContext

/** `Dispatchers.Main` on desktop: runs coroutines on the main looper's thread. */
object MainLooperDispatcher : MainCoroutineDispatcher() {
    private val handler = Handler(Looper.getMainLooper())

    override val immediate: MainCoroutineDispatcher get() = Immediate

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        handler.post(block)
    }

    override fun toString(): String = "Dispatchers.Main"

    private object Immediate : MainCoroutineDispatcher() {
        override val immediate: MainCoroutineDispatcher get() = this

        override fun isDispatchNeeded(context: CoroutineContext): Boolean =
            Looper.myLooper() !== Looper.getMainLooper()

        override fun dispatch(context: CoroutineContext, block: Runnable) =
            MainLooperDispatcher.dispatch(context, block)

        override fun toString(): String = "Dispatchers.Main.immediate"
    }
}
