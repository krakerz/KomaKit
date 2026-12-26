@file:Suppress("unused")

package android.text

interface GetChars : CharSequence {
    fun getChars(start: Int, end: Int, dest: CharArray, destoff: Int)
}

interface Spanned : CharSequence {
    fun <T> getSpans(start: Int, end: Int, type: Class<T>?): Array<T>
    fun getSpanStart(tag: Any?): Int
    fun getSpanEnd(tag: Any?): Int
    fun getSpanFlags(tag: Any?): Int
    fun nextSpanTransition(start: Int, limit: Int, type: Class<*>?): Int

    companion object {
        const val SPAN_POINT_MARK_MASK = 0x33
        const val SPAN_MARK_MARK = 0x11
        const val SPAN_MARK_POINT = 0x12
        const val SPAN_POINT_MARK = 0x21
        const val SPAN_POINT_POINT = 0x22
        const val SPAN_PARAGRAPH = 0x33
        const val SPAN_INCLUSIVE_EXCLUSIVE = SPAN_MARK_MARK
        const val SPAN_INCLUSIVE_INCLUSIVE = SPAN_MARK_POINT
        const val SPAN_EXCLUSIVE_EXCLUSIVE = SPAN_POINT_MARK
        const val SPAN_EXCLUSIVE_INCLUSIVE = SPAN_POINT_POINT
    }
}

interface Spannable : Spanned {
    fun setSpan(what: Any, start: Int, end: Int, flags: Int)
    fun removeSpan(what: Any)
}

/** Text plus spans, shared by [SpannableString] and [SpannableStringBuilder]. */
abstract class SpannableStringInternal internal constructor(source: CharSequence, from: Int, to: Int) :
    Spannable,
    GetChars {
    internal class Span(val what: Any, var start: Int, var end: Int, var flags: Int)

    internal val text = StringBuilder().append(source, from, to)
    internal val spans = mutableListOf<Span>()

    init {
        copySpans(source, from, to, 0)
    }

    /** Copies the spans of `from until to` of [source] so that [from] lands on [at]. */
    internal fun copySpans(source: CharSequence, from: Int, to: Int, at: Int) {
        if (source !is Spanned) return
        source.getSpans(from, to, Any::class.java).forEach { what ->
            val start = source.getSpanStart(what).coerceIn(from, to) - from + at
            val end = source.getSpanEnd(what).coerceIn(from, to) - from + at
            put(what, start, end, source.getSpanFlags(what))
        }
    }

    internal fun put(what: Any, start: Int, end: Int, flags: Int) {
        if (start < 0 || end < start || end > text.length) {
            throw IndexOutOfBoundsException("setSpan ($start ... $end) outside 0 ... ${text.length}")
        }
        spans.removeAll { it.what === what }
        spans += Span(what, start, end, flags)
    }

    override val length: Int
        get() = text.length

    override fun get(index: Int): Char = text[index]

    override fun toString(): String = text.toString()

    override fun getChars(start: Int, end: Int, dest: CharArray, destoff: Int) {
        text.toString().toCharArray(dest, destoff, start, end)
    }

    override fun setSpan(what: Any, start: Int, end: Int, flags: Int) = put(what, start, end, flags)

    override fun removeSpan(what: Any) {
        spans.removeAll { it.what === what }
    }

    @Suppress("UNCHECKED_CAST")
    override fun <T> getSpans(start: Int, end: Int, type: Class<T>?): Array<T> {
        val wanted: Class<*> = type ?: Any::class.java
        val found = spans.filter {
            val overlaps = it.start <= end && it.end >= start
            val onlyTouches = it.start != it.end && start != end && (it.start == end || it.end == start)
            overlaps && !onlyTouches && wanted.isInstance(it.what)
        }
        val result = java.lang.reflect.Array.newInstance(wanted, found.size) as Array<Any?>
        found.forEachIndexed { i, span -> result[i] = span.what }
        return result as Array<T>
    }

    override fun getSpanStart(tag: Any?): Int = spans.firstOrNull { it.what === tag }?.start ?: -1

    override fun getSpanEnd(tag: Any?): Int = spans.firstOrNull { it.what === tag }?.end ?: -1

    override fun getSpanFlags(tag: Any?): Int = spans.firstOrNull { it.what === tag }?.flags ?: 0

    override fun nextSpanTransition(start: Int, limit: Int, type: Class<*>?): Int {
        var next = limit
        spans.forEach {
            if (type == null || type.isInstance(it.what)) {
                if (it.start > start && it.start < next) next = it.start
                if (it.end > start && it.end < next) next = it.end
            }
        }
        return next
    }
}

open class SpannableString private constructor(source: CharSequence, from: Int, to: Int) :
    SpannableStringInternal(source, from, to) {
    constructor(source: CharSequence) : this(source, 0, source.length)

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        SpannableString(this, startIndex, endIndex)

    companion object {
        @JvmStatic
        fun valueOf(source: CharSequence): SpannableString = source as? SpannableString ?: SpannableString(source)
    }
}

open class SpannableStringBuilder(text: CharSequence, start: Int, end: Int) :
    SpannableStringInternal(text, start, end),
    Editable,
    Appendable {
    constructor() : this("", 0, 0)

    constructor(text: CharSequence) : this(text, 0, text.length)

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        SpannableStringBuilder(this, startIndex, endIndex)

    fun replace(start: Int, end: Int, tb: CharSequence, tbstart: Int, tbend: Int): SpannableStringBuilder {
        val piece = SpannableString(tb.subSequence(tbstart, tbend))
        val added = piece.length
        val delta = added - (end - start)
        val insertion = start == end

        // A "mark" end stays before inserted text, a "point" moves behind it.
        fun move(position: Int, kind: Int): Int = when {
            insertion && position == start -> if (kind == POINT) position + added else position
            position >= end && position > start -> position + delta
            position > start -> minOf(position, start + added)
            else -> position
        }
        text.replace(start, end, piece.toString())
        val iterator = spans.iterator()
        while (iterator.hasNext()) {
            val span = iterator.next()
            val wasEmpty = span.start == span.end
            span.start = move(span.start, span.flags and 0xF0 shr 4)
            span.end = move(span.end, span.flags and 0x0F).coerceAtLeast(span.start)
            val exclusive = span.flags and Spanned.SPAN_POINT_MARK_MASK == Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
            if (!wasEmpty && span.start == span.end && exclusive) iterator.remove()
        }
        copySpans(piece, 0, added, start)
        return this
    }

    fun replace(start: Int, end: Int, tb: CharSequence): SpannableStringBuilder =
        replace(start, end, tb, 0, tb.length)

    fun insert(where: Int, tb: CharSequence): SpannableStringBuilder = replace(where, where, tb)

    fun insert(where: Int, tb: CharSequence, start: Int, end: Int): SpannableStringBuilder =
        replace(where, where, tb, start, end)

    fun delete(start: Int, end: Int): SpannableStringBuilder = replace(start, end, "")

    fun clear() {
        replace(0, length, "")
    }

    fun clearSpans() = spans.clear()

    override fun append(value: CharSequence?): SpannableStringBuilder = insert(length, value ?: "null")

    override fun append(value: CharSequence?, startIndex: Int, endIndex: Int): SpannableStringBuilder =
        replace(length, length, value ?: "null", startIndex, endIndex)

    override fun append(value: Char): SpannableStringBuilder = insert(length, value.toString())

    fun append(text: CharSequence, what: Any, flags: Int): SpannableStringBuilder {
        val start = length
        append(text)
        setSpan(what, start, length, flags)
        return this
    }

    private companion object {
        const val POINT = 2
    }
}
