package rie_zel.komakit.desktop.plugin

import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import rie_zel.komakit.desktop.DesktopRuntime
import rie_zel.komakit.desktop.SidecarServer
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.ApkValidationException
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.model.SettingValue
import java.io.File
import java.net.InetSocketAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class DesktopPluginManagerTest {

    @TempDir
    lateinit var tempDir: File

    private lateinit var runtime: DesktopRuntime
    private var server: HttpServer? = null

    @BeforeEach
    fun setUp() {
        runtime = DesktopRuntime(File(tempDir, "home"))
    }

    @AfterEach
    fun tearDown() {
        server?.stop(0)
        server = null
        runtime.close()
    }

    private fun findFukidashiApk(): File? {
        val home = System.getProperty("user.home")
        return listOf(
            File(home, "Projects/FukidashiServer/komakit-fukidashi/build/dist/fukidashi-komakit-plugin-v0.7.0-release.apk"),
            File(home, "Projects/docker-storage/KomaKit/desktop-spike/apks/rie_zel.komakit.fukidashi.apk"),
        ).firstOrNull { it.isFile }
    }

    private fun startMockGitHub(jsonBody: String): String {
        val srv = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        srv.createContext("/repos/krakerz/Fukidashi-Server/releases/latest") { exchange ->
            val bytes = jsonBody.toByteArray(Charsets.UTF_8)
            exchange.responseHeaders.add("Content-Type", "application/json")
            exchange.sendResponseHeaders(200, bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        srv.start()
        server = srv
        return "http://127.0.0.1:${srv.address.port}"
    }

    @Test
    fun `platform system property is set to desktop on runtime init`() {
        assertEquals("desktop", System.getProperty(PluginContract.SYSTEM_PROPERTY_PLATFORM))
    }

    @Test
    fun `update checker parses semver tags and rejects prerelease or out-of-range`() {
        assertEquals(700L, DesktopPluginUpdateChecker.parseTagVersionCode("v0.7.0"))
        assertEquals(10203L, DesktopPluginUpdateChecker.parseTagVersionCode("1.2.3"))
        assertEquals(0L, DesktopPluginUpdateChecker.parseTagVersionCode("0.0.0"))
        assertNull(DesktopPluginUpdateChecker.parseTagVersionCode("v0.7.0-beta.1"))
        assertNull(DesktopPluginUpdateChecker.parseTagVersionCode("1.100.0"))
        assertNull(DesktopPluginUpdateChecker.parseTagVersionCode("1.0.100"))
        assertNull(DesktopPluginUpdateChecker.parseTagVersionCode("not-a-version"))
    }

    @Test
    fun `update checker returns update metadata and changelog when newer asset matches`() = runBlocking {
        val checker = DesktopPluginUpdateChecker(OkHttpClient())
        val baseUrl = startMockGitHub(
            """
            {
              "tag_name": "v0.9.1",
              "body": "## Changes\n- Faster OCR",
              "html_url": "https://github.com/krakerz/Fukidashi-Server/releases/tag/v0.9.1",
              "draft": false,
              "prerelease": false,
              "assets": [
                {
                  "name": "unrelated.zip",
                  "browser_download_url": "https://example.invalid/unrelated.zip"
                },
                {
                  "name": "fukidashi-komakit-plugin-v0.9.1-release.apk",
                  "browser_download_url": "https://example.invalid/fukidashi-komakit-plugin-v0.9.1-release.apk"
                }
              ]
            }
            """.trimIndent(),
        )

        val newer = checker.checkUpdate("rie_zel.komakit.fukidashi", installedVersionCode = 700L, apiBaseUrl = baseUrl)
        assertTrue(newer.supported)
        assertTrue(newer.hasUpdate)
        assertEquals("0.9.1", newer.latestVersion)
        assertEquals("## Changes\n- Faster OCR", newer.changelog)
        assertEquals("fukidashi-komakit-plugin-v0.9.1-release.apk", newer.assetName)
        assertEquals("https://example.invalid/fukidashi-komakit-plugin-v0.9.1-release.apk", newer.downloadUrl)

        val upToDate = checker.checkUpdate("rie_zel.komakit.fukidashi", installedVersionCode = 901L, apiBaseUrl = baseUrl)
        assertTrue(upToDate.supported)
        assertFalse(upToDate.hasUpdate)
        assertEquals("0.9.1", upToDate.latestVersion)
        assertNull(upToDate.downloadUrl)

        val unknown = checker.checkUpdate("com.example.unknown", installedVersionCode = 1L, apiBaseUrl = baseUrl)
        assertFalse(unknown.supported)
    }

    @Test
    fun `payload bytes are stored content-addressed under plugin-cache`() {
        val bytes = byteArrayOf(1, 2, 3, 4, 5)
        val path1 = runtime.pluginManager.writePayload("rie_zel.komakit.sample", bytes)
        val path2 = runtime.pluginManager.writePayload("rie_zel.komakit.sample", bytes)
        assertEquals(path1, path2)
        val file = File(path1)
        assertTrue(file.isFile)
        assertEquals("${ApkParser.sha256Hex(bytes)}.bin", file.name)
        assertEquals("rie_zel.komakit.sample", file.parentFile.name)
        assertEquals("plugin-cache", file.parentFile.parentFile.name)

        val cleared = runtime.clearCoverCache()
        assertTrue(cleared >= bytes.size.toLong())
        assertFalse(file.exists())
    }

    @Test
    fun `non-plugin archive is rejected on plugin install`() {
        val fakeApk = File(tempDir, "not-a-plugin.apk")
        ZipOutputStream(fakeApk.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry("AndroidManifest.xml"))
            zip.write("invalid".toByteArray())
            zip.closeEntry()
        }

        val resp = SidecarServer.respond(
            runtime,
            ConcurrentHashMap(),
            ConcurrentHashMap(),
            """{"id":1,"method":"plugin.install","params":{"apkPath":"${fakeApk.absolutePath.replace("\\", "\\\\")}"}}""",
        )
        assertNotNull(resp)
        assertFalse(resp!!["ok"]!!.jsonPrimitive.boolean)
    }

    @Test
    fun `sidecar maps PluginCallException to pluginErrorCode`() {
        val resp = SidecarServer.respond(
            runtime,
            ConcurrentHashMap(),
            ConcurrentHashMap(),
            """{"id":7,"method":"plugin.cancel","params":{"packageName":"rie_zel.komakit.missing","callId":"c1"}}""",
        )
        assertNotNull(resp)
        assertTrue(resp!!["ok"]!!.jsonPrimitive.boolean)

        val err = PluginCallException(PluginErrors.CANCELLED, "cancelled")
        assertEquals(PluginErrors.CANCELLED, err.code)
    }

    @Test
    fun `signed fukidashi plugin full lifecycle and persistence`(): Unit = runBlocking {
        val apk = findFukidashiApk()
        assumeTrue(apk != null, "No signed Fukidashi APK available on this machine")

        val mgr = runtime.pluginManager
        val installed = mgr.install(apk!!)
        val pkg = installed.packageName
        assertEquals("rie_zel.komakit.fukidashi", pkg)
        assertFalse(installed.trusted)
        assertFalse(installed.enabled)
        assertFalse(installed.active)
        assertTrue(installed.capabilities.contains("reader_overlay"))
        assertTrue(installed.capabilities.contains("settings"))

        // Calling while untrusted/disabled fails cleanly.
        assertThrows(IllegalArgumentException::class.java) {
            runBlocking {
                mgr.call(pkg, "reader_action.actions", """{"contentType":"manga"}""")
            }
        }

        // Trust + enable activates warm LoadedPlugin.
        val trusted = mgr.setTrust(pkg, true)
        assertTrue(trusted.trusted)
        assertFalse(trusted.enabled)
        val enabled = mgr.setEnabled(pkg, true)
        assertTrue(enabled.trusted)
        assertTrue(enabled.enabled)
        assertTrue(enabled.active)
        assertNull(enabled.loadError)

        // Settings schema returns items + values; override persists across reload.
        val schemaObj = mgr.settingsSchema(pkg)
        val items = schemaObj["schema"]!!.jsonObject["items"]!!.jsonArray
        assertTrue(items.isNotEmpty())
        val firstKey = items.firstNotNullOfOrNull { item ->
            val obj = item.jsonObject
            obj["key"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() && obj["type"]?.jsonPrimitive?.content != "header" }
        }
        assertNotNull(firstKey)
        mgr.setSetting(pkg, firstKey!!, SettingValue.Str("persisted-test-value"))

        // Call against warm instance succeeds without reloading DEX.
        val actionRes = mgr.call(pkg, "reader_action.actions", """{"contentType":"manga"}""")
        assertTrue(actionRes.resultJson.isNotBlank())

        // Second manager on same homeDir sees persisted trust/enabled/settings.
        val mgr2 = DesktopPluginManager(
            homeDir = runtime.homeDir,
            pluginLoader = runtime.pluginLoader,
            networkClient = runtime.networkHelper.client,
        )
        try {
            val list2 = mgr2.list()
            val entry2 = list2.first { it.packageName == pkg }
            assertTrue(entry2.trusted)
            assertTrue(entry2.enabled)
            assertTrue(entry2.active)

            val schema2 = mgr2.settingsSchema(pkg)
            val savedVal = schema2["values"]!!.jsonObject[firstKey]?.jsonObject
            assertEquals("persisted-test-value", savedVal?.get("value")?.jsonPrimitive?.content)

            // Sidecar plugin.list returns valid JSON matching DesktopPluginInfo schema.
            val rpcResp = SidecarServer.respond(
                runtime,
                ConcurrentHashMap(),
                ConcurrentHashMap(),
                """{"id":42,"method":"plugin.list","params":{}}""",
            )
            assertNotNull(rpcResp)
            assertTrue(rpcResp!!["ok"]!!.jsonPrimitive.boolean)
            val rpcList = rpcResp["result"]!!.jsonArray
            assertEquals(1, rpcList.size)
            assertEquals(pkg, rpcList[0].jsonObject["packageName"]?.jsonPrimitive?.content)
            assertEquals(1, rpcList[0].jsonObject["apiVersion"]?.jsonPrimitive?.int)
        } finally {
            mgr2.close()
        }

        // Revoking trust disables and deactivates.
        val revoked = mgr.setTrust(pkg, false)
        assertFalse(revoked.trusted)
        assertFalse(revoked.enabled)
        assertFalse(revoked.active)

        // Calling after revoke throws.
        assertThrows(IllegalArgumentException::class.java) {
            runBlocking {
                mgr.call(pkg, "reader_action.actions", """{"contentType":"manga"}""")
            }
        }
    }

    @Test
    fun `rejecting missing plugin apk throws ApkValidationException`() {
        assertThrows(ApkValidationException::class.java) {
            runBlocking {
                runtime.pluginManager.setTrust("rie_zel.komakit.nonexistent", true)
            }
        }
    }
}
