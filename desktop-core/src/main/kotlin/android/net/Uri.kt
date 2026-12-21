@file:Suppress("unused")

package android.net

import java.net.URI
import java.net.URLDecoder
import java.net.URLEncoder

/**
 * JVM-backed android.net.Uri implementation covering query/path/builder APIs used by extensions.
 */
class Uri private constructor(private val raw: String) {
    private val parsed: URI? = runCatching { URI(raw) }.getOrNull()

    val scheme: String? get() = parsed?.scheme ?: raw.substringBefore(":", "").takeIf { it.isNotEmpty() && raw.contains(":") }
    val host: String? get() = parsed?.host
    val port: Int get() = parsed?.port ?: -1
    val authority: String? get() = parsed?.rawAuthority
    val path: String? get() = parsed?.path
    val encodedPath: String? get() = parsed?.rawPath
    val query: String? get() = parsed?.query
    val encodedQuery: String? get() = parsed?.rawQuery
    val fragment: String? get() = parsed?.fragment
    val lastPathSegment: String? get() = pathSegments.lastOrNull()

    val pathSegments: List<String>
        get() = path.orEmpty().split('/').filter { it.isNotEmpty() }

    val queryParameterNames: Set<String>
        get() = queryPairs().map { it.first }.toCollection(linkedSetOf())

    fun getQueryParameter(key: String): String? =
        queryPairs().firstOrNull { it.first == key }?.second

    fun getQueryParameters(key: String): List<String> =
        queryPairs().filter { it.first == key }.map { it.second }

    fun getBooleanQueryParameter(key: String, defaultValue: Boolean): Boolean {
        val v = getQueryParameter(key)?.lowercase() ?: return defaultValue
        return v != "false" && v != "0"
    }

    fun buildUpon(): Builder = Builder().from(this)

    private fun queryPairs(): List<Pair<String, String>> {
        val q = encodedQuery ?: return emptyList()
        if (q.isEmpty()) return emptyList()
        return q.split('&').mapNotNull { part ->
            if (part.isEmpty()) return@mapNotNull null
            val eq = part.indexOf('=')
            if (eq < 0) {
                decode(part) to ""
            } else {
                decode(part.substring(0, eq)) to decode(part.substring(eq + 1))
            }
        }
    }

    override fun toString(): String = raw
    override fun equals(other: Any?): Boolean = other is Uri && raw == other.raw
    override fun hashCode(): Int = raw.hashCode()

    class Builder {
        private var scheme: String? = null
        private var authority: String? = null
        private var path: String? = null
        private var fragment: String? = null
        private val params = mutableListOf<Pair<String, String>>()

        fun from(uri: Uri): Builder = apply {
            scheme = uri.scheme
            authority = uri.authority
            path = uri.encodedPath
            fragment = uri.fragment
            params.clear()
            params.addAll(uri.queryPairs())
        }

        fun scheme(s: String?): Builder = apply { scheme = s }
        fun authority(a: String?): Builder = apply { authority = a }
        fun encodedAuthority(a: String?): Builder = apply { authority = a }
        fun path(p: String?): Builder = apply { path = p }
        fun encodedPath(p: String?): Builder = apply { path = p }
        fun fragment(f: String?): Builder = apply { fragment = f }
        fun clearQuery(): Builder = apply { params.clear() }

        fun appendPath(newSegment: String): Builder = apply {
            val encoded = encode(newSegment)
            path = when {
                path.isNullOrEmpty() -> "/$encoded"
                path!!.endsWith("/") -> "${path}$encoded"
                else -> "$path/$encoded"
            }
        }

        fun appendEncodedPath(newSegment: String): Builder = apply {
            path = when {
                path.isNullOrEmpty() -> "/$newSegment"
                path!!.endsWith("/") -> "${path}$newSegment"
                else -> "$path/$newSegment"
            }
        }

        fun appendQueryParameter(key: String, value: String?): Builder = apply {
            params.add(key to value.orEmpty())
        }

        fun build(): Uri {
            val sb = StringBuilder()
            if (!scheme.isNullOrEmpty()) sb.append(scheme).append(':')
            if (authority != null) sb.append("//").append(authority)
            if (!path.isNullOrEmpty()) sb.append(path)
            if (params.isNotEmpty()) {
                sb.append('?')
                sb.append(params.joinToString("&") { "${encode(it.first)}=${encode(it.second)}" })
            }
            if (fragment != null) sb.append('#').append(fragment)
            return Uri(sb.toString())
        }
    }

    companion object {
        @JvmField
        val EMPTY: Uri = Uri("")

        @JvmStatic
        fun parse(uriString: String?): Uri = Uri(uriString.orEmpty())

        @JvmStatic
        fun encode(s: String?): String =
            if (s == null) "" else URLEncoder.encode(s, Charsets.UTF_8).replace("+", "%20")

        @JvmStatic
        fun decode(s: String?): String =
            if (s == null) "" else URLDecoder.decode(s, Charsets.UTF_8)
    }
}
