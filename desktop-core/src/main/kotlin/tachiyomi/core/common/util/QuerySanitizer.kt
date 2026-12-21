@file:Suppress("unused")

package tachiyomi.core.common.util

object QuerySanitizer {
    fun String.sanitize(): String = trim()
}
