@file:Suppress("unused")

package android.text.util

import android.text.Spannable
import android.text.Spanned
import android.text.style.URLSpan

/** Web and email links only; phone numbers and map addresses are not detected. */
object Linkify {
    const val WEB_URLS = 1
    const val EMAIL_ADDRESSES = 2
    const val PHONE_NUMBERS = 4
    const val MAP_ADDRESSES = 8
    const val ALL = 15

    private val email = Regex("""[\w.+-]+@[\w-]+(\.[\w-]+)+""")
    private val web = Regex(
        """(?<![@\w.-])((https?|rtsp|ftp)://[^\s<>"]+|(www\.|([a-z0-9-]+\.)+(com|net|org|io|me|gg|co)\b)[^\s<>"]*)""",
        RegexOption.IGNORE_CASE,
    )

    @JvmStatic
    fun addLinks(text: Spannable, mask: Int): Boolean {
        text.getSpans(0, text.length, URLSpan::class.java).forEach { text.removeSpan(it) }
        var added = false

        fun link(start: Int, end: Int, url: String) {
            if (text.getSpans(start, end, URLSpan::class.java).isNotEmpty()) return
            text.setSpan(URLSpan(url), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            added = true
        }
        if (mask and EMAIL_ADDRESSES != 0) {
            email.findAll(text).forEach { link(it.range.first, it.range.last + 1, "mailto:${it.value}") }
        }
        if (mask and WEB_URLS != 0) {
            web.findAll(text).forEach {
                val found = it.value.trimEnd('.', ',', ';', ':', '!', '?', ')', '\'')
                val url = if ("://" in found) found else "http://$found"
                link(it.range.first, it.range.first + found.length, url)
            }
        }
        return added
    }
}
