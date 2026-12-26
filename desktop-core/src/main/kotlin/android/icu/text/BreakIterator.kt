@file:Suppress("unused")

package android.icu.text

import java.text.CharacterIterator
import java.text.BreakIterator as JdkBreakIterator

open class BreakIterator internal constructor(
    private val delegate: JdkBreakIterator,
) {
    open fun first(): Int = delegate.first()

    open fun next(): Int = delegate.next()

    open fun getRuleStatus(): Int = WORD_NONE

    open fun setText(newText: CharacterIterator) {
        delegate.text = newText
    }

    companion object {
        const val DONE = JdkBreakIterator.DONE
        const val WORD_NONE = 0

        @JvmStatic
        fun getCharacterInstance(): BreakIterator = BreakIterator(JdkBreakIterator.getCharacterInstance())

        @JvmStatic
        fun getWordInstance(): BreakIterator = BreakIterator(JdkBreakIterator.getWordInstance())
    }
}
