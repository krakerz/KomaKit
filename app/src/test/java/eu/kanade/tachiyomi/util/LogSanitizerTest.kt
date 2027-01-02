package eu.kanade.tachiyomi.util

import io.kotest.matchers.shouldBe
import io.kotest.matchers.string.shouldContain
import io.kotest.matchers.string.shouldNotContain
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.ByteArrayInputStream
import java.io.File
import java.nio.charset.StandardCharsets
import java.util.zip.ZipFile

class LogSanitizerTest {

    @Test
    fun `redacts HTTP sensitive headers and standalone auth schemes`() {
        val sanitizer = LogSanitizer()
        val input = """
            Authorization: Basic dXNlcjpzZWNyZXQ=
            Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.payload.sig
            Proxy-Authorization: Bearer proxy_token_12345
            Cookie: session_id=abc123; theme=dark
            Set-Cookie: sid=xyz789; HttpOnly
            X-Api-Key: sk-live-99999999
            X-Auth-Token: auth_tok_12345
            X-Access-Token: acc_tok_12345
            X-Csrf-Token: csrf_tok_12345
            X-Session-Token: sess_tok_12345
            Header dump {Authorization: Bearer mylongtoken123, Accept: application/json}
            Raw header failed with Basic Zm9vOmJhcg== in request
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldNotContain "dXNlcjpzZWNyZXQ="
        output shouldNotContain "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9"
        output shouldNotContain "proxy_token_12345"
        output shouldNotContain "abc123"
        output shouldNotContain "xyz789"
        output shouldNotContain "sk-live-99999999"
        output shouldNotContain "auth_tok_12345"
        output shouldNotContain "acc_tok_12345"
        output shouldNotContain "csrf_tok_12345"
        output shouldNotContain "sess_tok_12345"
        output shouldNotContain "mylongtoken123"
        output shouldNotContain "Zm9vOmJhcg=="
        output shouldContain "Authorization: <redacted>"
        output shouldContain "Accept: application/json"
        output shouldContain "Basic <redacted>"
    }

    @Test
    fun `redacts URL userinfo, host, and sensitive query params while preserving structure`() {
        val sanitizer = LogSanitizer()
        val input = "GET https://alice:s3cr3t@suwayomi.home.example.com:4567/api/v1/manga?token=xyz123&page=2"

        val output = sanitizer.sanitize(input)

        output shouldBe "GET https://<redacted-creds>@<host-1>:4567/api/v1/manga?token=<redacted>&page=2"
    }

    @Test
    fun `pseudonymizes private IPs deterministically across URLs and bare exception lines`() {
        val sanitizer = LogSanitizer()
        val input = """
            Connecting to http://192.168.1.50:4567/api/v1/about
            java.net.ConnectException: Failed to connect to /192.168.1.50:4567
            Tailscale endpoint https://100.80.12.34:8080/health
            Timeout reaching 100.80.12.34:8080
            Other LAN server http://10.0.0.5:9000/
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldContain "http://<private-ip-1>:4567/api/v1/about"
        output shouldContain "Failed to connect to /<private-ip-1>:4567"
        output shouldContain "https://<private-ip-2>:8080/health"
        output shouldContain "Timeout reaching <private-ip-2>:8080"
        output shouldContain "http://<private-ip-3>:9000/"
        output shouldNotContain "192.168.1.50"
        output shouldNotContain "100.80.12.34"
        output shouldNotContain "10.0.0.5"
    }

    @Test
    fun `preserves allowlisted technical hosts`() {
        val sanitizer = LogSanitizer()
        val input = """
            Update check: https://api.github.com/repos/foo/bar/releases
            Health check: http://localhost:8080/health
            Loopback: http://127.0.0.1:9090/ping
            IPv6 loopback: http://[::1]:8080/
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldBe input
    }

    @Test
    fun `redacts sensitive JSON fields, kv pairs, and installation ID`() {
        val sanitizer = LogSanitizer()
        val input = """
            Installation ID: 550e8400-e29b-41d4-a716-446655440000
            Body: {"username":"bob","password":"secret","access_token":"abc","email":"bob@example.com"}
            Form: user=bob&password=mypassword&api_key=key123&page=1
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldContain "Installation ID: <redacted>"
        output shouldContain "\"username\":\"bob\""
        output shouldContain "\"password\":\"<redacted>\""
        output shouldContain "\"access_token\":\"<redacted>\""
        output shouldContain "\"email\":\"<redacted>\""
        output shouldContain "password=<redacted>"
        output shouldContain "api_key=<redacted>"
        output shouldContain "page=1"
        output shouldNotContain "550e8400-e29b-41d4-a716-446655440000"
        output shouldNotContain "mypassword"
        output shouldNotContain "key123"
        output shouldNotContain "bob@example.com"
    }

    @Test
    fun `redacts emails, SD card UUIDs, and local user home paths`() {
        val sanitizer = LogSanitizer()
        val input = """
            Contact alice@example.org or alice@example.org again and bob@test.net
            Path: /storage/1A2B-3C4D/KomaKit/downloads
            URI: content://com.android.externalstorage.documents/tree/1A2B-3C4D
            Linux: /home/alice/Projects/KomaKit
            Mac: /Users/bob/Library/Application Support
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldContain "Contact <email-1> or <email-1> again and <email-2>"
        output shouldContain "/storage/<sd-card>/KomaKit/downloads"
        output shouldContain "content://com.android.externalstorage.documents/tree/<sd-card>"
        output shouldContain "/home/<user>/Projects/KomaKit"
        output shouldContain "/Users/<user>/Library/Application Support"
        output shouldNotContain "1A2B-3C4D"
        output shouldNotContain "/home/alice/"
        output shouldNotContain "/Users/bob/"
    }

    @Test
    fun `does not mangle version numbers`() {
        val sanitizer = LogSanitizer()
        val input = """
            App version: 0.9.0
            Android 17.0.1
            Release v10.2.3.4
            version 192.168.1.1
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldBe input
    }

    @Test
    fun `redacts private domains and bracketed IPv6 hosts`() {
        val sanitizer = LogSanitizer()
        val input = """
            http://nas.local:8080/
            http://reader.ts.net/
            http://myserver/api
            http://[2001:db8::1]:8080/data
        """.trimIndent()

        val output = sanitizer.sanitize(input)

        output shouldBe """
            http://<private-host-1>:8080/
            http://<private-host-2>/
            http://<private-host-3>/api
            http://[<ip-1>]:8080/data
        """.trimIndent()
    }

    @Test
    fun `tailUtf8 keeps tail with marker and preserves multi-byte UTF-8 boundaries`() {
        val prefix = "a".repeat(20)
        // 'é' is 2 bytes in UTF-8 (0xC3 0xA9)
        val raw = (prefix + "ééend").toByteArray(StandardCharsets.UTF_8)
        // Requesting 6 bytes cuts right into the middle of the first 'é'
        val result = DiagnosticLogBundler.tailUtf8(ByteArrayInputStream(raw), maxBytes = 6)

        result shouldContain "[... truncated to last 1 KB ...]"
        result shouldContain "éend"
        result shouldNotContain "\uFFFD"
    }

    @Test
    fun `writeDiagnosticZip writes expected sanitized entries`(@TempDir tempDir: File) {
        val sanitizer = LogSanitizer()
        val zipFile = File(tempDir, "komakit-logs-test.zip")
        val entries = mapOf(
            "device-info.txt" to sanitizer.sanitize("App version: 0.9.0\nInstallation ID: abc-123"),
            "extensions-and-plugins.txt" to DiagnosticLogBundler.formatExtensionsAndPluginsReport(
                extensions = listOf(
                    DiagnosticLogBundler.InstalledExtensionReportItem(
                        name = "Test Ext",
                        pkgName = "eu.kanade.tachiyomi.extension.en.test",
                        versionName = "1.4.2",
                        versionCode = 142,
                        availableVersionName = "1.4.3",
                        isObsolete = false,
                    ),
                ),
                plugins = listOf(
                    DiagnosticLogBundler.PluginReportItem(
                        id = "rie_zel.komakit.bundled.anilist",
                        name = "AniList",
                        origin = "Bundled",
                        enabled = true,
                        trust = "NOT_REQUIRED",
                        status = "Ready",
                        capabilities = listOf("SETTINGS", "TRACKER"),
                    ),
                ),
            ),
            "crash.txt" to sanitizer.sanitize("ConnectException: http://192.168.1.50:4567/api?token=secret"),
        )

        DiagnosticLogBundler.writeDiagnosticZip(zipFile, entries)

        ZipFile(zipFile).use { zip ->
            val names = zip.entries().toList().map { it.name }
            names shouldBe listOf("crash.txt", "device-info.txt", "extensions-and-plugins.txt")

            val deviceInfo = zip.getInputStream(zip.getEntry("device-info.txt")).bufferedReader().readText()
            deviceInfo shouldContain "Installation ID: <redacted>"
            deviceInfo shouldNotContain "abc-123"

            val extReport = zip.getInputStream(zip.getEntry("extensions-and-plugins.txt")).bufferedReader().readText()
            extReport shouldContain "Extensions: 1 installed, 1 outdated, 0 obsolete"
            extReport shouldContain "Available: 1.4.3"
            extReport shouldContain "Plugins: 1 installed"
            extReport shouldContain "Origin: Bundled"

            val crash = zip.getInputStream(zip.getEntry("crash.txt")).bufferedReader().readText()
            crash shouldContain "http://<private-ip-1>:4567/api?token=<redacted>"
            crash shouldNotContain "192.168.1.50"
            crash shouldNotContain "secret"
        }
    }
}
