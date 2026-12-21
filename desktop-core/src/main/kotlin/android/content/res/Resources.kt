@file:Suppress("unused")

package android.content.res

import android.util.DisplayMetrics
import rie_zel.komakit.desktop.compat.compatUnsupported

open class Resources {
    private val metrics = DisplayMetrics()

    open fun getDisplayMetrics(): DisplayMetrics = metrics
    open fun getString(id: Int): String = compatUnsupported("Resources", "getString($id)")
    open fun getDrawable(id: Int): Any = compatUnsupported("Resources", "getDrawable($id)")
    open fun getIdentifier(name: String, defType: String?, defPackage: String?): Int = 0
}
