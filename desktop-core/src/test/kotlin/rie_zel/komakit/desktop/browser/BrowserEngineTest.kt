package rie_zel.komakit.desktop.browser

import com.sun.net.httpserver.HttpServer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.network.StoredCookie
import java.io.File
import java.net.InetSocketAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** A normal but invisible window, so tests never open one on the screen. */
private val INVISIBLE = listOf("--ozone-platform=headless")

/** Run as its own JVM by the kill test: starts both browsers and waits to be killed. */
fun main(args: Array<String>) {
    val host = BrowserHost(File(args[0]), extraArgs = INVISIBLE)
    BrowserMode.entries.forEach { host.acquire(it) }
    println("ready")
    Thread.sleep(120_000)
}

class BrowserEngineTest {

    private lateinit var tempDir: File

    private lateinit var server: HttpServer
    private val requests = ConcurrentHashMap<String, Map<String, String>>()
    private val hosts = mutableListOf<BrowserHost>()
    private val home by lazy { File(tempDir, "home") }

    @BeforeEach
    fun setUp() {
        tempDir = createBrowserTestTempDir("komakit-browser-engine-")
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            val uri = exchange.requestURI
            requests[uri.path] = exchange.requestHeaders.entries
                .associate { it.key.lowercase() to it.value.joinToString() } + ("query" to uri.query.orEmpty())
            exchange.responseHeaders.add("Set-Cookie", "secret=s1; HttpOnly; Path=/; SameSite=Lax")
            exchange.responseHeaders.add("Content-Type", "text/html")
            val body = "<script>fetch('/report?' + navigator.webdriver)</script>".toByteArray()
            exchange.sendResponseHeaders(200, body.size.toLong())
            runCatching { exchange.responseBody.use { it.write(body) } }
        }
        server.start()
    }

    @AfterEach
    fun tearDown() {
        hosts.forEach { it.close() }
        server.stop(0)
        await("browser processes to end") { browserPids().isEmpty() }
        if (::tempDir.isInitialized) deleteBrowserTestTempDir(tempDir)
    }

    private fun url(path: String) = "http://127.0.0.1:${server.address.port}$path"

    private fun browserHost(idleTimeout: Duration = 60.seconds): BrowserHost {
        assumeTrue(runCatching { BrowserLocator(home).find() }.isSuccess, "no browser installed")
        return BrowserHost(home, extraArgs = INVISIBLE, idleTimeout = idleTimeout).also(hosts::add)
    }

    /** Processes whose command line names this test's folder. Linux only; empty elsewhere. */
    private fun browserPids(): List<Long> = File("/proc").listFiles().orEmpty().mapNotNull { dir ->
        val pid = dir.name.toLongOrNull()?.takeIf { it != ProcessHandle.current().pid() } ?: return@mapNotNull null
        val command = runCatching { File(dir, "cmdline").readText() }.getOrDefault("")
        pid.takeIf { tempDir.path in command }
    }

    private fun await(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (!condition()) {
            assertTrue(System.nanoTime() < deadline, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    private fun open(browser: BrowserProcess, path: String) {
        browser.cdp.call(
            "Target.createTarget",
            buildJsonObject {
                put("url", url(path))
                put("newWindow", true)
            },
        )
    }

    private fun cookies(browser: BrowserProcess): List<JsonObject> =
        browser.cdp.call("Storage.getCookies").getValue("cookies").jsonArray.map { it.jsonObject }

    private fun setCookies(browser: BrowserProcess, params: List<JsonObject>) {
        browser.cdp.call("Storage.setCookies", buildJsonObject { put("cookies", JsonArray(params)) })
    }

    @Test
    fun `window mode reads HttpOnly cookies and is not marked as automated`() {
        browserHost().acquire(BrowserMode.WINDOW).use { lease ->
            open(lease.browser, "/page")
            await("the page's report") { requests.containsKey("/report") }
            assertEquals("false", requests.getValue("/report")["query"])
            val secret = siteCookies(cookies(lease.browser), "127.0.0.1").single()
            assertEquals("s1", secret.value)
            assertTrue(secret.httpOnly && secret.hostOnly)
            assertEquals("Lax", secret.sameSite)
        }
    }

    @Test
    fun `headless sends a user agent without HeadlessChrome and remembers it`() {
        val host = browserHost()
        host.acquire(BrowserMode.HEADLESS).use { lease ->
            assertFalse("Headless" in lease.browser.userAgent, lease.browser.userAgent)
            open(lease.browser, "/page")
            await("the page's report") { requests.containsKey("/report") }
            assertEquals("false", requests.getValue("/report")["query"])
            assertEquals(lease.browser.userAgent, requests.getValue("/page")["user-agent"])
            println("client hints sent by headless: ${requests.getValue("/page").filterKeys { "sec-ch" in it }}")
        }
        val cache = File(home, "browser/headless-ua.txt")
        val (product, userAgent) = cache.readLines()
        // A browser update: the cached product no longer matches.
        host.close()
        cache.writeText("Chrome/1.0\nstale agent")
        browserHost().acquire(BrowserMode.HEADLESS).use { assertEquals(userAgent, it.browser.userAgent) }
        assertEquals(listOf(product, userAgent), cache.readLines())
    }

    @Test
    fun `cookies survive the round trip through the browser`() {
        val later = (System.currentTimeMillis() / 1000 + 3600) * 1000
        val session = 253402300799999L
        val sent = listOf(
            StoredCookie("host", "1", "example.com", expiresAt = later, hostOnly = true),
            StoredCookie("domain", "2", "example.com", expiresAt = later, secure = true, httpOnly = true),
            StoredCookie("session", "3", "www.example.com", path = "/a", expiresAt = session, hostOnly = true),
            StoredCookie("none", "4", "example.com", expiresAt = later, secure = true, sameSite = "None"),
        )
        browserHost().acquire(BrowserMode.WINDOW).use { lease ->
            setCookies(lease.browser, sent.map { it.toCdp() })
            val read = siteCookies(cookies(lease.browser), "example.com")
            assertEquals(sent.sortedBy { it.name }, read.sortedBy { it.name })
            assertEquals(emptyList<StoredCookie>(), siteCookies(cookies(lease.browser), "other.com"))

            setCookies(lease.browser, cookies(lease.browser).map(::cdpDeletion))
            assertEquals(emptyList<JsonObject>(), cookies(lease.browser))
        }
    }

    @Test
    fun `a partitioned cookie is read and deleted`() {
        val partitioned = buildJsonObject {
            put("name", "cf_clearance")
            put("value", "p")
            put("domain", ".example.com")
            put("path", "/")
            put("secure", true)
            put("sameSite", "None")
            put(
                "partitionKey",
                buildJsonObject {
                    put("topLevelSite", "https://example.com")
                    put("hasCrossSiteAncestor", false)
                },
            )
        }
        browserHost().acquire(BrowserMode.HEADLESS).use { lease ->
            setCookies(lease.browser, listOf(partitioned))
            assertEquals("p", siteCookies(cookies(lease.browser), "example.com").single().value)
            setCookies(lease.browser, cookies(lease.browser).map(::cdpDeletion))
            assertEquals(emptyList<JsonObject>(), cookies(lease.browser))
        }
    }

    @Test
    fun `errors and oversized messages fail alone`() {
        browserHost().acquire(BrowserMode.HEADLESS).use { lease ->
            val cdp = lease.browser.cdp
            val error = assertThrows(CdpException::class.java) { cdp.call("No.such") }
            assertTrue(error.message.orEmpty().startsWith("No.such: "), error.message)
            val huge = buildJsonObject { put("data", "x".repeat(16 * 1024 * 1024)) }
            assertThrows(ExecutionException::class.java) { cdp.send("Browser.getVersion", huge).get() }
            assertTrue(cdp.isOpen)
            cdp.call("Browser.getVersion")

            val events = ConcurrentHashMap.newKeySet<String>()
            cdp.onEvent(null) { events.add(it.method) }
            cdp.call("Target.setDiscoverTargets", buildJsonObject { put("discover", true) })
            open(lease.browser, "/event")
            await("a target event") { "Target.targetCreated" in events }
        }
    }

    @Test
    fun `one process per mode, stopped when idle and replaced when dead`() {
        val host = browserHost(idleTimeout = 1.seconds)
        val first = host.acquire(BrowserMode.HEADLESS)
        val second = host.acquire(BrowserMode.HEADLESS)
        assertTrue(first.browser === second.browser)
        assertEquals(2, host.openLeases(BrowserMode.HEADLESS))

        val root = first.browser.process.toHandle()
        val handles = root.descendants().use { it.toList() } + root
        handles.forEach { it.destroyForcibly() }
        await("the browser to die") { !first.browser.isAlive && handles.none { it.isAlive } }
        val third = host.acquire(BrowserMode.HEADLESS)
        assertNotEquals(first.browser.debugPort, third.browser.debugPort)
        third.browser.cdp.call("Browser.getVersion")

        listOf(first, second, third, third).forEach { it.close() }
        assertEquals(0, host.openLeases(BrowserMode.HEADLESS))
        await("the idle stop") { browserPids().isEmpty() }
        // Removed just after the last process is gone.
        await("the pid file to be removed") { !File(home, "browser/headless.pid").exists() }
    }

    @Test
    fun `closing stdin ends the browser`() {
        assumeTrue(File("/proc/self/cmdline").exists(), "Linux only")
        browserHost().acquire(BrowserMode.WINDOW).use { lease ->
            assertTrue(browserPids().isNotEmpty())
            lease.browser.process.outputStream.close()
            await("the watchdog") { browserPids().isEmpty() }
        }
    }

    @Test
    fun `a killed JVM leaves no browser behind`() {
        assumeTrue(File("/proc/self/cmdline").exists(), "Linux only")
        assumeTrue(runCatching { BrowserLocator(home).find() }.isSuccess, "no browser installed")
        val java = File(System.getProperty("java.home"), "bin/java").path
        val child = ProcessBuilder(
            java,
            "-cp",
            System.getProperty("java.class.path"),
            "rie_zel.komakit.desktop.browser.BrowserEngineTestKt",
            home.path,
        ).redirectError(ProcessBuilder.Redirect.INHERIT).start()
        try {
            assertEquals("ready", child.inputReader().readLine())
            val profiles = browserPids().map { File("/proc/$it/cmdline").readText() }
            for (mode in listOf("headless", "window")) {
                assertTrue(profiles.any { "browser/$mode" in it }, "$mode browser is not running")
            }
        } finally {
            child.destroyForcibly().waitFor()
        }
        await("the watchdogs") { browserPids().isEmpty() }
    }

    @Test
    fun `a browser left by an earlier run is ended but a reused pid is not`() {
        assumeTrue(File("/proc/self/cmdline").exists(), "Linux only")
        browserHost()
        val pidFile = File(home, "browser/headless.pid").apply { parentFile.mkdirs() }
        val left = ProcessBuilder("sleep", "60").start()
        val other = ProcessBuilder("sleep", "60").start()
        try {
            val started = left.info().startInstant().get().toEpochMilli()
            pidFile.writeText("${left.pid()} $started")
            hosts.last().acquire(BrowserMode.HEADLESS).close()
            assertFalse(left.isAlive)

            hosts.last().close()
            pidFile.writeText("${other.pid()} ${started - 100_000}")
            browserHost().acquire(BrowserMode.HEADLESS).close()
            assertTrue(other.isAlive)
        } finally {
            left.destroyForcibly()
            other.destroyForcibly()
        }
    }

    @Test
    fun `locator takes the first name in order and snaps last`() {
        fun find(vararg present: String) = BrowserLocator(
            home,
            env = { if (it == "PATH") "/usr/bin:/snap/bin" else null },
            osName = "Linux",
            isExecutable = { it in present.map(::File) },
        ).find()

        assertEquals("chromium", find("/usr/bin/opera", "/usr/bin/chromium").name)
        assertEquals("opera", find("/snap/bin/chromium", "/usr/bin/opera").name)
        assertEquals(File("/snap/bin/chromium"), find("/snap/bin/chromium").executable)
        val error = assertThrows(BrowserNotFoundException::class.java) { find() }
        assertTrue(error.message.orEmpty().startsWith("No supported browser found."), error.message)
    }

    @Test
    fun `locator checks the Windows install folders`() {
        val env = mapOf("ProgramFiles" to "/pf", "ProgramFiles(x86)" to "/pf86", "LocalAppData" to "/local")
        val chrome = File("/local", "Google/Chrome/Application/chrome.exe")
        val edge = File("/pf86", "Microsoft/Edge/Application/msedge.exe")
        fun find(vararg present: File) =
            BrowserLocator(home, env::get, "Windows 11") { it in present }.find()

        assertEquals(chrome, find(edge, chrome).executable)
        assertEquals("Microsoft Edge", find(edge).name)
    }

    @Test
    fun `configured path wins and does not fall back once gone`() {
        val exe = File(tempDir, "my-browser").apply {
            writeText("")
            setExecutable(true)
        }
        val locator = BrowserLocator(home)
        assertThrows(IllegalArgumentException::class.java) { locator.setConfiguredPath("relative/browser") }
        assertThrows(IllegalArgumentException::class.java) { locator.setConfiguredPath(tempDir.path) }
        locator.setConfiguredPath(exe.path)
        assertEquals(exe, BrowserLocator(home).find().executable)

        exe.delete()
        val error = assertThrows(BrowserNotFoundException::class.java) { locator.find() }
        assertTrue(exe.path in error.message.orEmpty(), error.message)

        locator.setConfiguredPath(null)
        assertNull(locator.configuredPath())
    }

    @Test
    fun `CDP cookies map to stored cookies`() {
        fun raw(value: String, partition: String? = null) = buildJsonObject {
            put("name", "n")
            put("value", value)
            put("domain", ".Example.com")
            put("path", "/")
            put("expires", -1)
            put("session", true)
            if (partition != null) put("partitionKey", buildJsonObject { put("topLevelSite", partition) })
        }

        val own = raw("own", "https://example.com")
        val plain = raw("plain")
        val foreign = raw("foreign", "https://other.com")
        assertEquals("own", siteCookies(listOf(plain, foreign, own), "example.com").single().value)
        assertEquals("plain", siteCookies(listOf(foreign, plain), "example.com").single().value)
        assertEquals(emptyList<StoredCookie>(), siteCookies(listOf(foreign), "example.com"))
        assertNull(cdpToStored(raw("caf\u00e9")))
        assertNull(cdpToStored(raw(" padded ")))
        assertEquals(253402300799999L, cdpToStored(plain)?.expiresAt)

        val cookie = StoredCookie("n", "v", "example.com", sameSite = "None")
        assertNull(cookie.toCdp()["sameSite"])
        assertNull(cookie.toCdp()["expires"])
        assertEquals("None", cookie.copy(secure = true).toCdp()["sameSite"]?.jsonPrimitive?.content)
        assertEquals("example.co.uk", siteOf("https://a.example.co.uk/".toHttpUrl()))
        assertEquals("127.0.0.1", siteOf("http://127.0.0.1/".toHttpUrl()))
    }

    @Test
    fun `cookie store keeps clearance user agents and loads old files`() {
        val file = File(tempDir, "cookies.json")
        val url = "https://www.example.com/".toHttpUrl()
        file.writeText(
            """[{"name":"old","value":"1","domain":"example.com","path":"/","expiresAt":253402300799999}]""",
        )
        val store = SharedCookieStore(file)
        assertEquals("old=1", store.getCookieString(url.toString()))

        val clearance = StoredCookie("cf_clearance", "a", "example.com", secure = true, userAgent = "UA")
        val other = StoredCookie("id", "x", "example.com")
        store.merge(listOf(clearance, other))
        assertEquals("UA", store.clearanceUserAgent(url, "old=1; cf_clearance=a"))
        assertNull(store.clearanceUserAgent(url, "cf_clearance=b"))
        assertNull(store.clearanceUserAgent("https://other.com/".toHttpUrl(), "cf_clearance=a"))

        // Refreshed over HTTP: the User-Agent carries over, and SameSite is kept.
        store.setCookieString(url.toString(), "cf_clearance=b; Domain=example.com; Secure; SameSite=None")
        val reloaded = SharedCookieStore(file)
        assertEquals("UA", reloaded.clearanceUserAgent(url, "cf_clearance=b"))
        assertEquals("none", reloaded.snapshot().first { it.name == "cf_clearance" }.sameSite?.lowercase())

        reloaded.merge(emptyList(), removed = listOf(other.copy(value = "changed"), clearance))
        assertEquals(3, reloaded.snapshot().size)
        reloaded.merge(emptyList(), removed = listOf(other))
        reloaded.removeClearance(url)
        assertEquals(listOf("old"), reloaded.snapshot().map { it.name })
    }
}
