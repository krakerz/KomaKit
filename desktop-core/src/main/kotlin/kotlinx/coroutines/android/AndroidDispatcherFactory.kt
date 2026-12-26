@file:Suppress("unused")

package kotlinx.coroutines.android

import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.MainCoroutineDispatcher
import kotlinx.coroutines.internal.MainDispatcherFactory
import rie_zel.komakit.desktop.compat.MainLooperDispatcher

/** The name is fixed: with `android.os.Build` on the classpath, kotlinx.coroutines loads exactly this class by reflection. */
@OptIn(InternalCoroutinesApi::class)
class AndroidDispatcherFactory : MainDispatcherFactory {
    override val loadPriority: Int get() = 0

    override fun createDispatcher(allFactories: List<MainDispatcherFactory>): MainCoroutineDispatcher =
        MainLooperDispatcher
}
