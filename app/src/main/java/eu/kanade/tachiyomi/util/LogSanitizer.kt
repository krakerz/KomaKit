package eu.kanade.tachiyomi.util

/**
 * Redacts credentials, tokens, personal identifiers, URL hosts, LAN/Tailscale IPs,
 * emails, and local storage identifiers from diagnostic logs.
 *
 * Instantiate one [LogSanitizer] per exported bundle so pseudonymized placeholders
 * (e.g. `<host-1>`, `<private-ip-1>`) stay consistent across all files in that bundle.
 */
class LogSanitizer {

    private val privateIps = linkedMapOf<String, String>()
    private val publicIps = linkedMapOf<String, String>()
    private val privateHosts = linkedMapOf<String, String>()
    private val publicHosts = linkedMapOf<String, String>()
    private val emails = linkedMapOf<String, String>()

    fun sanitize(input: String): String {
        if (input.isEmpty()) return input
        return input.split('\n').joinToString("\n", transform = ::sanitizeLine)
    }

    fun sanitizeLine(line: String): String {
        if (line.isEmpty()) return line

        var result = line

        // 1. Installation ID lines (e.g. startup debug info in XLog files)
        result = INSTALLATION_ID_REGEX.replace(result, "$1<redacted>")

        // 2. HTTP sensitive headers and standalone auth schemes
        result = SENSITIVE_HEADER_REGEX.replace(result, "$1: <redacted>")
        result = AUTH_SCHEME_REGEX.replace(result, "$1 <redacted>")

        // 3. URL userinfo credentials (must run before email & host replacement)
        result = URL_USERINFO_REGEX.replace(result, "$1<redacted-creds>@")

        // 4. Sensitive query parameters
        result = SENSITIVE_QUERY_PARAM_REGEX.replace(result, "$1$2=<redacted>")

        // 5. Sensitive JSON string fields and plain key=value pairs
        result = SENSITIVE_JSON_FIELD_REGEX.replace(result, "\"$1\":\"<redacted>\"")
        result = SENSITIVE_KV_REGEX.replace(result, "$1=<redacted>")

        // 6. Email addresses
        result = EMAIL_REGEX.replace(result) { match ->
            pseudonymize(emails, match.value.lowercase(), "email")
        }

        // 7. URL hostnames & IPs, then bare private IPv4 addresses
        result = URL_HOST_REGEX.replace(result) { match ->
            val prefix = match.groupValues[1]
            val host = match.groupValues[2]
            prefix + sanitizeHost(host)
        }
        result = BARE_IPV4_REGEX.replace(result) { match ->
            val start = match.range.first
            val preceding = result.substring(0, start)
            if (VERSION_PREFIX_REGEX.containsMatchIn(preceding)) {
                return@replace match.value
            }
            val octets = parseIpv4(match.value) ?: return@replace match.value
            if (isPrivateOrLocalIpv4(octets)) {
                pseudonymize(privateIps, match.value, "private-ip")
            } else {
                match.value
            }
        }

        // 8. Storage volume UUIDs & local user home paths
        result = STORAGE_UUID_REGEX.replace(result, "/storage/<sd-card>/")
        result = EXTERNAL_STORAGE_TREE_UUID_REGEX.replace(
            result,
            "content://com.android.externalstorage.documents/tree/<sd-card>",
        )
        result = HOME_DIR_LINUX_REGEX.replace(result, "/home/<user>/")
        result = HOME_DIR_MAC_REGEX.replace(result, "/Users/<user>/")

        return result
    }

    private fun sanitizeHost(rawHost: String): String {
        if (rawHost.isEmpty() || (rawHost.startsWith('<') && rawHost.endsWith('>'))) {
            return rawHost
        }

        val lower = rawHost.lowercase()
        if (lower in ALLOWED_HOSTS) {
            return rawHost
        }

        // Bracketed IPv6
        if (lower.startsWith('[') && lower.endsWith(']')) {
            return "[${pseudonymize(publicIps, lower, "ip")}]"
        }

        // IPv4
        val octets = parseIpv4(lower)
        if (octets != null) {
            return if (isPrivateOrLocalIpv4(octets)) {
                pseudonymize(privateIps, lower, "private-ip")
            } else {
                pseudonymize(publicIps, lower, "ip")
            }
        }

        // Private/local domain or single-label hostname
        val isPrivateHost = !lower.contains('.') ||
            PRIVATE_DOMAIN_SUFFIXES.any { lower.endsWith(it) }
        return if (isPrivateHost) {
            pseudonymize(privateHosts, lower, "private-host")
        } else {
            pseudonymize(publicHosts, lower, "host")
        }
    }

    private fun pseudonymize(map: MutableMap<String, String>, key: String, prefix: String): String {
        return map.getOrPut(key) { "<$prefix-${map.size + 1}>" }
    }

    private fun parseIpv4(candidate: String): IntArray? {
        val parts = candidate.split('.')
        if (parts.size != 4) return null
        val octets = IntArray(4)
        for (i in 0 until 4) {
            val part = parts[i]
            if (part.isEmpty() || part.length > 3 || !part.all { it in '0'..'9' }) return null
            val value = part.toIntOrNull() ?: return null
            if (value !in 0..255) return null
            octets[i] = value
        }
        return octets
    }

    private fun isPrivateOrLocalIpv4(o: IntArray): Boolean {
        val a = o[0]
        val b = o[1]
        return a == 10 || // 10.0.0.0/8
            (a == 172 && b in 16..31) || // 172.16.0.0/12
            (a == 192 && b == 168) || // 192.168.0.0/16
            (a == 100 && b in 64..127) || // 100.64.0.0/10 (Tailscale / CGNAT)
            (a == 169 && b == 254) // 169.254.0.0/16 (link-local)
    }

    companion object {
        private val ALLOWED_HOSTS = setOf(
            "localhost",
            "127.0.0.1",
            "[::1]",
            "github.com",
            "api.github.com",
            "raw.githubusercontent.com",
            "objects.githubusercontent.com",
            "schemas.android.com",
            "developer.android.com",
            "android.com",
            "googleapis.com",
            "w3.org",
            "mozilla.org",
        )

        private val PRIVATE_DOMAIN_SUFFIXES = listOf(
            ".local",
            ".lan",
            ".home",
            ".internal",
            ".ts.net",
        )

        private val INSTALLATION_ID_REGEX = Regex(
            """(?i)(Installation ID\s*:\s*)\S+""",
        )

        private val SENSITIVE_HEADER_REGEX = Regex(
            """(?i)\b(Authorization|Proxy-Authorization|Cookie|Set-Cookie|X-Api-Key|X-Auth-Token|X-Access-Token|X-Csrf-Token|X-Session-Token)\s*:\s*[^\r\n,]+""",
        )

        private val AUTH_SCHEME_REGEX = Regex(
            """(?i)\b(Basic|Bearer)\s+[A-Za-z0-9+/=._~-]{8,}""",
        )

        private val URL_USERINFO_REGEX = Regex(
            """([a-zA-Z][a-zA-Z0-9+.-]*://)([^/\s@]+)@""",
        )

        private val SENSITIVE_QUERY_PARAM_REGEX = Regex(
            """(?i)([?&])(token|access_token|refresh_token|id_token|api_key|apikey|key|secret|client_secret|password|passwd|pwd|pass|auth|session|session_id|sessionid|sid|sig|signature|cookie|code|jwt)=([^&\s#"'`]+)""",
        )

        private val SENSITIVE_JSON_FIELD_REGEX = Regex(
            """(?i)"(password|passwd|pwd|pass|secret|client_secret|token|access_token|refresh_token|id_token|api_key|apikey|authorization|cookie|session|session_id|sessionid|email)"\s*:\s*"(?:[^"\\]|\\.)*"""",
        )

        private val SENSITIVE_KV_REGEX = Regex(
            """(?i)\b(password|passwd|pwd|secret|client_secret|access_token|refresh_token|api_key|apikey|session_id|sessionid)=([^\s&,"'\]}]+)""",
        )

        private val EMAIL_REGEX = Regex(
            """(?<![\w.+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}(?![\w.-])""",
        )

        private val URL_HOST_REGEX = Regex(
            """(?i)((?:https?|wss?|ftp)://(?:<redacted-creds>@)?)(\[[0-9a-f:]+]|[^\s/:?#"'<>)\],}]+)""",
        )

        private val BARE_IPV4_REGEX = Regex(
            """(?<![\w.])(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})(?![\w.])""",
        )

        private val VERSION_PREFIX_REGEX = Regex(
            """(?i)(?:\bversion\s+|v)$""",
        )

        private val STORAGE_UUID_REGEX = Regex(
            """/storage/[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}/""",
        )

        private val EXTERNAL_STORAGE_TREE_UUID_REGEX = Regex(
            """content://com\.android\.externalstorage\.documents/tree/[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}""",
        )

        private val HOME_DIR_LINUX_REGEX = Regex(
            """/home/[^/\s]+/""",
        )

        private val HOME_DIR_MAC_REGEX = Regex(
            """/Users/[^/\s]+/""",
        )
    }
}
