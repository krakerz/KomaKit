@file:Suppress("unused")

package android.icu.text

import java.text.Normalizer

open class Normalizer2 private constructor(private val casefold: Boolean) {
    open fun normalize(src: CharSequence): String {
        val normalized = Normalizer.normalize(src, Normalizer.Form.NFKC)
        return if (casefold) normalized.lowercase() else normalized
    }

    companion object {
        private val nfkcCasefold = Normalizer2(casefold = true)

        @JvmStatic
        fun getNFKCCasefoldInstance(): Normalizer2 = nfkcCasefold
    }
}
