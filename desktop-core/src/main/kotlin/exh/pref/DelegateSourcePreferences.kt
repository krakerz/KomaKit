@file:Suppress("unused")

package exh.pref

class DelegateSourcePreferences {
    class BoolPref {
        fun get(): Boolean = false
    }

    val delegateSources: BoolPref = BoolPref()
}
