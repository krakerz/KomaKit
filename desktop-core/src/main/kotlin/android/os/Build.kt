@file:Suppress("unused")

package android.os

import java.util.Locale

class LocaleList(vararg locales: Locale) {
    private val list: List<Locale> = locales.toList()

    fun get(index: Int): Locale = list[index]
    fun size(): Int = list.size
    fun isEmpty(): Boolean = list.isEmpty()
    fun toLanguageTags(): String = list.joinToString(",") { it.toLanguageTag() }

    companion object {
        @JvmStatic
        fun getDefault(): LocaleList = LocaleList(Locale.getDefault())

        @JvmStatic
        fun getAdjustedDefault(): LocaleList = getDefault()

        @JvmStatic
        fun forLanguageTags(list: String?): LocaleList {
            if (list.isNullOrBlank()) return LocaleList()
            return LocaleList(*list.split(",").map { Locale.forLanguageTag(it.trim()) }.toTypedArray())
        }
    }
}

object Build {
    const val ID: String = "komakit-desktop"
    const val MANUFACTURER: String = "Desktop"
    const val BRAND: String = "KomaKit"
    const val MODEL: String = "Desktop"
    const val DEVICE: String = "desktop"
    const val PRODUCT: String = "komakit-desktop"
    const val FINGERPRINT: String = "KomaKit/desktop/1.0"
    const val SUPPORTED_ABIS_PLACEHOLDER: String = "jvm"

    object VERSION {
        const val SDK_INT: Int = 34
        const val RELEASE: String = "14"
        const val CODENAME: String = "REL"
    }

    @Suppress("ktlint:standard:class-naming")
    object VERSION_CODES {
        const val LOLLIPOP = 21
        const val M = 23
        const val N = 24
        const val O = 26
        const val P = 28
        const val Q = 29
        const val R = 30
        const val S = 31
        const val TIRAMISU = 33
        const val UPSIDE_DOWN_CAKE = 34
    }
}

object Process {
    @JvmStatic
    fun myPid(): Int = ProcessHandle.current().pid().toInt()

    @JvmStatic
    fun myUid(): Int = 10000

    @JvmStatic
    fun myTid(): Int = Thread.currentThread().threadId().toInt()
}

open class RemoteException(message: String? = null) : Exception(message)
class DeadObjectException(message: String? = null) : RemoteException(message)
