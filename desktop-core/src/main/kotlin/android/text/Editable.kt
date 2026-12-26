@file:Suppress("unused")

package android.text

interface Editable : CharSequence

interface TextWatcher {
    fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int)
    fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int)
    fun afterTextChanged(s: Editable)
}

internal class SimpleEditable(initial: CharSequence = "") : Editable {
    private val buffer = StringBuilder(initial)

    override val length: Int
        get() = buffer.length

    override fun get(index: Int): Char = buffer[index]

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = buffer.subSequence(startIndex, endIndex)

    fun setContent(text: CharSequence?) {
        buffer.setLength(0)
        if (text != null) {
            buffer.append(text)
        }
    }

    override fun toString(): String = buffer.toString()
}
