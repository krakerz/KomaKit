@file:Suppress("unused")

package android.hardware.display

import android.view.Display
import android.view.Surface
import rie_zel.komakit.desktop.compat.compatUnsupported

open class DisplayManager private constructor() {
    open fun createVirtualDisplay(
        name: String,
        width: Int,
        height: Int,
        densityDpi: Int,
        surface: Surface?,
        flags: Int,
    ): VirtualDisplay? = compatUnsupported("DisplayManager", "createVirtualDisplay")
}

open class VirtualDisplay private constructor() {
    open fun getDisplay(): Display = compatUnsupported("VirtualDisplay", "getDisplay")

    open fun release(): Unit = compatUnsupported("VirtualDisplay", "release")
}
