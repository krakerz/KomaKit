package rie_zel.komakit.desktop.browser

/**
 * Matches URLs or origins against Chromium WebView origin rules:
 * - `"*"` matches every origin (including opaque `"null"` and `about:blank`).
 * - `<scheme>://<host>[:<port>]` matches that exact origin (normalizing default ports 80/443).
 * - `<scheme>://` + `*.<domain>[:<port>]` matches strict subdomains of `<domain>`.
 */
object OriginRules {
    private data class ParsedOrigin(val scheme: String, val host: String, val port: Int?)

    fun isWildcardAll(rules: Collection<String>): Boolean = rules.any { it.trim() == "*" }

    fun matches(rules: Array<String>, originOrUrl: String): Boolean = matches(rules.asList(), originOrUrl)

    fun matches(rules: Collection<String>, originOrUrl: String): Boolean {
        if (rules.isEmpty()) return false
        if (isWildcardAll(rules)) return true
        val target = parse(originOrUrl) ?: return false
        for (raw in rules) {
            val rule = parse(raw) ?: continue
            if (target.scheme != rule.scheme || target.port != rule.port) continue
            if (rule.host.startsWith("*.")) {
                val suffix = rule.host.substring(1) // ".example.com"
                if (target.host.endsWith(suffix) && target.host.length > suffix.length) return true
            } else if (target.host == rule.host) {
                return true
            }
        }
        return false
    }

    /** Returns a normalized `scheme://host[:port]` string, or `""` for opaque/invalid inputs. */
    fun originStringOf(url: String): String {
        val parsed = parse(url) ?: return ""
        val port = parsed.port?.takeIf { it != defaultPort(parsed.scheme) }
        return if (port != null) "${parsed.scheme}://${parsed.host}:$port" else "${parsed.scheme}://${parsed.host}"
    }

    /** JS expression evaluating to `true` when `location.origin` matches any rule in [rules]. */
    fun jsOriginCondition(rules: Collection<String>): String {
        if (isWildcardAll(rules)) return "true"
        val checks = rules.mapNotNull { raw ->
            val rule = parse(raw) ?: return@mapNotNull null
            val portExpr = when (val p = rule.port) {
                null -> "true"
                defaultPort(rule.scheme) -> "(u.port===''||u.port==='$p')"
                else -> "u.port==='$p'"
            }
            val hostExpr = if (rule.host.startsWith("*.")) {
                val suffix = rule.host.substring(1).replace("'", "\\'")
                "(u.hostname.endsWith('$suffix')&&u.hostname.length>${suffix.length})"
            } else {
                "u.hostname==='${rule.host.replace("'", "\\'")}'"
            }
            "(u.protocol==='${rule.scheme}:'&&$hostExpr&&$portExpr)"
        }
        if (checks.isEmpty()) return "false"
        return "(function(){try{var u=new URL(location.href);return ${checks.joinToString("||")};}catch(e){return false;}})()"
    }

    private fun defaultPort(scheme: String): Int? = when (scheme) {
        "http", "ws" -> 80
        "https", "wss" -> 443
        else -> null
    }

    private fun parse(raw: String): ParsedOrigin? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed.equals("null", ignoreCase = true)) return null
        val sep = trimmed.indexOf("://")
        if (sep <= 0) return null
        val scheme = trimmed.substring(0, sep).lowercase()
        val after = trimmed.substring(sep + 3)
        val authority = after.substringBefore('/').substringBefore('?').substringBefore('#')
            .substringAfterLast('@')
        if (authority.isEmpty()) return null

        val host: String
        val explicitPort: Int?
        if (authority.startsWith("[")) {
            val close = authority.indexOf(']')
            if (close <= 1) return null
            host = authority.substring(0, close + 1).lowercase()
            val rest = authority.substring(close + 1)
            explicitPort = when {
                rest.isEmpty() -> null
                rest.startsWith(":") -> rest.substring(1).toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
                else -> return null
            }
        } else {
            val colon = authority.indexOf(':')
            if (colon < 0) {
                host = authority.lowercase()
                explicitPort = null
            } else {
                if (authority.indexOf(':', colon + 1) >= 0) return null
                host = authority.substring(0, colon).lowercase()
                explicitPort = authority.substring(colon + 1).toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            }
        }
        if (host.isEmpty()) return null
        return ParsedOrigin(scheme, host, explicitPort ?: defaultPort(scheme))
    }
}
