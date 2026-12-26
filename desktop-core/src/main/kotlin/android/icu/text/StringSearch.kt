@file:Suppress("unused")

package android.icu.text

import java.text.CharacterIterator

abstract class SearchIterator internal constructor(
    protected var targetText: CharacterIterator,
) {
    protected var allowOverlapping: Boolean = false
    protected var matchStart: Int = DONE
    protected var matchLength: Int = 0

    abstract fun first(): Int

    abstract fun next(): Int

    open fun getMatchedText(): String? {
        if (matchStart == DONE || matchLength <= 0) return null
        val saved = targetText.index
        return try {
            buildString(matchLength) {
                var ch = targetText.setIndex(matchStart)
                repeat(matchLength) {
                    if (ch != CharacterIterator.DONE) {
                        append(ch)
                        ch = targetText.next()
                    }
                }
            }
        } finally {
            targetText.setIndex(saved)
        }
    }

    open fun setOverlapping(allowOverlap: Boolean) {
        allowOverlapping = allowOverlap
    }

    companion object {
        const val DONE = -1
    }
}

open class StringSearch(
    private var pattern: String,
    target: CharacterIterator,
    private val collator: RuleBasedCollator,
) : SearchIterator(target) {
    private var searchFrom: Int = target.beginIndex

    open fun setPattern(pattern: String) {
        this.pattern = pattern
        matchStart = DONE
        matchLength = 0
        searchFrom = targetText.beginIndex
    }

    open fun setTarget(text: CharacterIterator) {
        targetText = text
        matchStart = DONE
        matchLength = 0
        searchFrom = text.beginIndex
    }

    override fun first(): Int {
        searchFrom = targetText.beginIndex
        matchStart = DONE
        matchLength = 0
        return next()
    }

    override fun next(): Int {
        if (pattern.isEmpty()) {
            matchStart = DONE
            matchLength = 0
            return DONE
        }
        val text = readTarget()
        val base = targetText.beginIndex
        val startOffset = (searchFrom - base).coerceAtLeast(0)
        val pLen = pattern.length
        var i = startOffset
        while (i + pLen <= text.length) {
            val candidate = text.substring(i, i + pLen)
            if (collator.compare(candidate, pattern) == 0) {
                matchStart = base + i
                matchLength = pLen
                searchFrom = if (allowOverlapping) base + i + 1 else base + i + pLen
                return matchStart
            }
            i++
        }
        matchStart = DONE
        matchLength = 0
        searchFrom = targetText.endIndex
        return DONE
    }

    private fun readTarget(): String {
        val saved = targetText.index
        return try {
            buildString {
                var ch = targetText.first()
                while (ch != CharacterIterator.DONE) {
                    append(ch)
                    ch = targetText.next()
                }
            }
        } finally {
            targetText.setIndex(saved)
        }
    }
}
