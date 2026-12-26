@file:Suppress("unused")

package android.icu.text

import java.util.Locale
import java.text.Collator as JdkCollator
import java.text.RuleBasedCollator as JdkRuleBasedCollator

abstract class Collator : Comparator<Any?> {
    internal abstract val delegate: JdkCollator

    open fun compare(source: String, target: String): Int = delegate.compare(source, target)

    override fun compare(o1: Any?, o2: Any?): Int = compare(o1 as String, o2 as String)

    open fun setStrength(newStrength: Int) {
        delegate.strength = newStrength
    }

    open fun getStrength(): Int = delegate.strength

    open fun setDecomposition(decompositionMode: Int) {
        delegate.decomposition = decompositionMode
    }

    open fun getDecomposition(): Int = delegate.decomposition

    open fun freeze(): Collator = this

    companion object {
        const val PRIMARY = JdkCollator.PRIMARY
        const val SECONDARY = JdkCollator.SECONDARY
        const val TERTIARY = JdkCollator.TERTIARY
        const val IDENTICAL = JdkCollator.IDENTICAL

        const val NO_DECOMPOSITION = JdkCollator.NO_DECOMPOSITION
        const val CANONICAL_DECOMPOSITION = JdkCollator.CANONICAL_DECOMPOSITION

        @JvmStatic
        fun getInstance(): Collator = RuleBasedCollator(JdkCollator.getInstance())

        @JvmStatic
        fun getInstance(locale: Locale): Collator = RuleBasedCollator(JdkCollator.getInstance(locale))
    }
}

open class RuleBasedCollator internal constructor(
    override val delegate: JdkCollator,
) : Collator() {
    private var frozen = false
    private var caseLevel = false
    private var numericCollation = false

    constructor(rules: String) : this(JdkRuleBasedCollator(rules))

    override fun compare(source: String, target: String): Int {
        if (!numericCollation) return super.compare(source, target)
        val result = super.compare(sortableNumbers(source), sortableNumbers(target))
        return if (result == 0 && getStrength() == IDENTICAL) super.compare(source, target) else result
    }

    override fun setStrength(newStrength: Int) {
        check(!frozen) { "Collator is frozen" }
        super.setStrength(newStrength)
    }

    override fun setDecomposition(decompositionMode: Int) {
        check(!frozen) { "Collator is frozen" }
        super.setDecomposition(decompositionMode)
    }

    open fun setCaseLevel(flag: Boolean) {
        check(!frozen) { "Collator is frozen" }
        caseLevel = flag
    }

    open fun isCaseLevel(): Boolean = caseLevel

    open fun setNumericCollation(flag: Boolean) {
        check(!frozen) { "Collator is frozen" }
        numericCollation = flag
    }

    open fun isNumericCollation(): Boolean = numericCollation

    override fun freeze(): Collator {
        frozen = true
        return this
    }

    /**
     * [text] with every run of digits rewritten so that comparing digit by digit orders the runs by value.
     * Comparing the pieces one by one instead would let a case difference before a number outweigh the number.
     */
    private fun sortableNumbers(text: String): String = buildString {
        var i = 0
        while (i < text.length) {
            var codePoint = text.codePointAt(i)
            if (!Character.isDigit(codePoint)) {
                appendCodePoint(codePoint)
                i += Character.charCount(codePoint)
                continue
            }
            val digits = StringBuilder()
            while (Character.isDigit(codePoint)) {
                val digit = Character.digit(codePoint, 10)
                if (digit != 0 || digits.isNotEmpty()) digits.append(digit)
                i += Character.charCount(codePoint)
                if (i == text.length) break
                codePoint = text.codePointAt(i)
            }
            // The number of digits goes first, itself led by a 9 for each of its digits but one and a 0:
            // 7 -> 01 7, 42 -> 02 42, a number of twelve digits -> 9012 followed by the digits.
            val length = digits.length.toString()
            repeat(length.length - 1) { append('9') }
            append('0').append(length).append(digits)
        }
    }
}
