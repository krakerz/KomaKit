@file:Suppress("unused")

package android.content.res

import android.util.DisplayMetrics
import rie_zel.komakit.desktop.compat.compatUnsupported

open class Configuration {
    @JvmField var uiMode: Int = 0
}

open class TypedArray {
    open fun recycle() {}
}

open class Resources {
    private val metrics = DisplayMetrics()
    private val configuration = Configuration()

    open fun getDisplayMetrics(): DisplayMetrics = metrics
    open fun getConfiguration(): Configuration = configuration
    open fun getString(id: Int): String = compatUnsupported("Resources", "getString($id)")
    open fun getDrawable(id: Int): Any = compatUnsupported("Resources", "getDrawable($id)")
    open fun getIdentifier(name: String, defType: String?, defPackage: String?): Int = 0

    companion object {
        private val system = Resources()

        @JvmStatic
        fun getSystem(): Resources = system
    }
}
