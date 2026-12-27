package rie_zel.komakit.desktop.browser

import android.content.DesktopContext
import com.sun.net.httpserver.HttpServer
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import rie_zel.komakit.desktop.DesktopRuntime
import rie_zel.komakit.desktop.SidecarServer
import rie_zel.komakit.desktop.network.ChallengeKind
import rie_zel.komakit.desktop.network.ChallengeRequiredException
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.network.StoredCookie
import java.io.File
import java.net.InetSocketAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

private val INVISIBLE = listOf("--ozone-platform=headless")

class BrowserSessionsTest {

    private lateinit var tempDir: File

    private lateinit var server: HttpServer
    private lateinit var host: BrowserHost
    private val home by lazy { File(tempDir, "home") }
    private val store = SharedCookieStore()
    private val open = mutableListOf<BrowserSessions>()
    private val clients = mutableListOf<OkHttpClient>()

    /** The Cookie header each path was last asked with. */
    private val seen: MutableMap<String, String> = ConcurrentHashMap()

    @Volatile
    private var clearedAgent = ""

    @BeforeEach
    fun setUp() {
        tempDir = createBrowserTestTempDir("komakit-browser-sessions-")
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            val path = exchange.requestURI.path
            val cookie = exchange.requestHeaders.getFirst("Cookie").orEmpty()
            val agent = exchange.requestHeaders.getFirst("User-Agent").orEmpty()
            seen[path] = cookie
            val name = if (path == "/waf") "aws-waf-token" else "cf_clearance"
            val headers = exchange.responseHeaders
            headers.add("Content-Type", "text/html")
            var code = 200
            var body = "ok"
            when (path) {
                "/cf", "/waf" -> if ("$name=ok" in cookie && agent == clearedAgent) {
                    headers.add("Set-Cookie", "after=1; Path=/")
                } else {
                    clearedAgent = agent
                    code = if (path == "/waf") 202 else 403
                    if (path == "/waf") headers.add("x-amzn-waf-action", "challenge") else headers.add("cf-mitigated", "challenge")
                    body = "<script>setTimeout(() => { document.cookie = '$name=ok; path=/; max-age=3600'; " +
                        "location.reload() }, 1000)</script>"
                }
                "/stuck" -> code = 403
                "/login" -> {
                    headers.add("Set-Cookie", "sid=new; Path=/; HttpOnly")
                    headers.add("Set-Cookie", "old=; Path=/; Max-Age=0")
                }
            }
            exchange.sendResponseHeaders(code, body.length.toLong())
            runCatching { exchange.responseBody.use { it.write(body.toByteArray()) } }
        }
        server.start()
        assumeTrue(runCatching { BrowserLocator(home).find() }.isSuccess, "no browser installed")
        host = BrowserHost(home, extraArgs = INVISIBLE)
    }

    @AfterEach
    fun tearDown() {
        open.forEach { it.close() }
        if (::host.isInitialized) host.close()
        if (::server.isInitialized) server.stop(0)
        clients.forEach { it.cache?.close() }
        if (::tempDir.isInitialized) deleteBrowserTestTempDir(tempDir)
    }

    private fun url(path: String) = "http://127.0.0.1:${server.address.port}$path".toHttpUrl()

    private fun sessions(host: BrowserHost = this.host, challengeTimeout: Duration = 1.minutes) =
        BrowserSessions(host, store, pollInterval = 400.milliseconds, challengeTimeout = challengeTimeout).also(open::add)

    private fun await(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(20)
        while (!condition()) {
            assertTrue(System.nanoTime() < deadline, "timed out waiting for $what")
            Thread.sleep(30)
        }
    }

    /** Also waits for the window and the lease to go. */
    private fun ended(sessions: BrowserSessions): SessionInfo {
        await("the session to end") { sessions.current()?.state != SessionState.RUNNING }
        await("the lease") { host.openLeases(BrowserMode.WINDOW) == 0 }
        return sessions.current()!!
    }

    private fun <T> browser(block: (CdpConnection) -> T): T =
        host.acquire(BrowserMode.WINDOW).use { block(it.browser.cdp) }

    private fun pages() = browser { cdp ->
        cdp.call("Target.getTargets").getValue("targetInfos").jsonArray.map { it.jsonObject }
            .filter { it.getValue("type").jsonPrimitive.content == "page" }
            .map { it.getValue("targetId").jsonPrimitive.content }
    }

    private fun closeWindow() = pages().forEach { id ->
        // The window of an earlier session may be closing by itself at this moment.
        browser { runCatching { it.call("Target.closeTarget", buildJsonObject { put("targetId", id) }) } }
    }

    /** A closed window can still be listed for a moment. */
    private fun awaitNoWindow() = await("the window to close") { pages().isEmpty() }

    private fun killBrowser() = host.acquire(BrowserMode.WINDOW).use { lease ->
        val root = lease.browser.process.toHandle()
        (root.descendants().use { it.toList() } + root).forEach { it.destroyForcibly() }
    }

    private fun values() = store.snapshot().associate { it.name to it.value }

    @Test
    fun `a solved challenge lets the same request through`() {
        val client = NetworkHelper(DesktopContext(baseDir = File(tempDir, "host")), store).client.also(clients::add)
        for ((path, kind) in listOf("/cf" to ChallengeKind.CLOUDFLARE, "/waf" to ChallengeKind.AWS_WAF)) {
            val request = Request.Builder().url(url(path)).build()
            val challenge = assertThrows(ChallengeRequiredException::class.java) { client.newCall(request).execute() }.challenge
            assertEquals(kind, challenge.kind)
            val sessions = sessions()
            val started = sessions.open(challenge.url, SessionPurpose.CHALLENGE, kind)
            assertTrue(started.finishesItself && started.state == SessionState.RUNNING)
            assertEquals(started.id, sessions.open(challenge.url, SessionPurpose.CHALLENGE, kind).id)
            assertThrows(IllegalStateException::class.java) { sessions.open(challenge.url, SessionPurpose.SITE, null) }

            val end = ended(sessions)
            assertEquals(SessionState.SOLVED, end.state, end.error)
            assertEquals("1", values()["after"])
            awaitNoWindow()
            client.newCall(request).execute().use { assertEquals(200, it.code) }
        }
    }

    @Test
    fun `a site session keeps logins and logouts, also when the user closes the window`() {
        val old = StoredCookie("old", "1", "127.0.0.1", hostOnly = true)
        for (closedByUser in listOf(true, false)) {
            store.clear()
            store.merge(listOf(old, StoredCookie("kept", "1", "127.0.0.1", hostOnly = true), old.copy(domain = "other.test")))
            browser { cdp ->
                val foreign = StoredCookie("foreign", "1", "example.com").toCdp()
                cdp.call("Storage.setCookies", buildJsonObject { put("cookies", JsonArray(listOf(foreign))) })
            }
            seen.clear()
            val sessions = sessions()
            val id = sessions.open(url("/login"), SessionPurpose.SITE, null).id
            await("the page") { "/login" in seen }
            assertTrue("old=1" in seen.getValue("/login") && "kept=1" in seen.getValue("/login"))
            // Long enough for a poll to see the page's cookies.
            Thread.sleep(1500)
            assertNull(values()["sid"])
            if (closedByUser) closeWindow() else sessions.finish(id)

            val end = ended(sessions)
            assertEquals(SessionState.DONE, end.state, end.error)
            assertEquals(
                setOf("sid 127.0.0.1", "kept 127.0.0.1", "old other.test"),
                store.snapshot().map { "${it.name} ${it.domain}" }.toSet(),
            )
            assertNull(sessions.finish(id + 1))
            assertEquals(end, sessions.cancel(id))
        }
    }

    @Test
    fun `an unsolved challenge changes nothing in the store`() {
        val clearance = StoredCookie("cf_clearance", "old", "127.0.0.1", hostOnly = true, userAgent = "UA")
        store.merge(listOf(clearance))
        fun start(sessions: BrowserSessions): Long {
            seen.clear()
            val id = sessions.open(url("/stuck"), SessionPurpose.CHALLENGE, ChallengeKind.CLOUDFLARE).id
            await("the page") { "/stuck" in seen }
            assertFalse("cf_clearance" in seen.getValue("/stuck"))
            return id
        }

        val sessions = sessions()
        assertEquals(SessionState.CANCELLED, sessions.cancel(start(sessions))?.state)
        // The next one waits for the cancelled one's window to close.
        start(sessions)
        closeWindow()
        assertEquals(SessionState.CANCELLED, ended(sessions).state)
        awaitNoWindow()

        val short = sessions(challengeTimeout = 1.seconds)
        start(short)
        assertEquals(SessionState.TIMED_OUT, ended(short).state)
        awaitNoWindow()
        assertEquals(listOf(clearance), store.snapshot())
    }

    @Test
    fun `finish and cancel work before the window opens`() {
        val sessions = sessions()
        val first = sessions.open(url("/login"), SessionPurpose.SITE, null).id
        assertEquals(SessionState.CANCELLED, sessions.cancel(first)?.state)
        val second = sessions.open(url("/login"), SessionPurpose.SITE, null).id
        assertEquals(SessionState.DONE, sessions.finish(second)?.state)
        ended(sessions)
        awaitNoWindow()
        assertTrue(seen.isEmpty() && store.snapshot().isEmpty())
    }

    @Test
    fun `quitting the browser keeps a login but fails an unsolved check`() {
        val site = sessions()
        site.open(url("/login"), SessionPurpose.SITE, null)
        await("the page") { "/login" in seen }
        // Long enough for a poll to see the page's cookies.
        Thread.sleep(1500)
        killBrowser()
        assertEquals(SessionState.DONE, ended(site).state)
        assertEquals("new", values()["sid"])

        val check = sessions()
        check.open(url("/stuck"), SessionPurpose.CHALLENGE, ChallengeKind.CLOUDFLARE)
        await("the page") { "/stuck" in seen }
        killBrowser()
        val died = ended(check)
        assertEquals(SessionState.FAILED, died.state)
        assertEquals("The browser was closed or stopped working", died.error)
    }

    @Test
    fun `a missing browser fails the session`() {
        val none = BrowserHost(home, BrowserLocator(home, env = { null }, osName = "Linux"), INVISIBLE)
        val missing = sessions(none)
        missing.open(url("/cf"), SessionPurpose.CHALLENGE, ChallengeKind.CLOUDFLARE)
        val failed = ended(missing)
        assertEquals(SessionState.FAILED, failed.state)
        assertTrue(failed.error.orEmpty().startsWith("No supported browser found. Install"), failed.error)
    }

    @Test
    fun `the server answers while a session runs`() {
        val runtime = DesktopRuntime(home, host)
        fun call(method: String, params: String = "{}"): JsonObject {
            val start = System.nanoTime()
            val reply = SidecarServer.respond(runtime, mutableMapOf(), mutableMapOf(), """{"id":1,"method":"$method","params":$params}""")!!
            assertTrue(System.nanoTime() - start < TimeUnit.SECONDS.toNanos(1), "$method waited")
            return reply
        }
        fun JsonObject.text(key: String) = getValue(key).jsonPrimitive.content
        fun JsonObject.result() = getValue("result").jsonObject
        try {
            assertEquals(JsonNull, call("browser.status").result()["session"])
            assertEquals("false", call("browser.open", """{"url":"file:///etc/passwd","purpose":"site"}""").text("ok"))
            assertEquals("false", call("browser.cancel", """{"id":1}""").text("ok"))
            assertEquals("false", call("browser.set_path", """{"path":"relative"}""").text("ok"))
            assertEquals(JsonNull, call("browser.set_path", """{"path":null}""").result()["configuredPath"])

            val session = call("browser.open", """{"url":"${url("/stuck")}","purpose":"challenge","kind":"aws_waf_captcha"}""").result()
            assertEquals(setOf("id", "state", "url", "host", "purpose", "finishesItself", "error"), session.keys)
            assertEquals("running challenge false", "${session.text("state")} ${session.text("purpose")} ${session.text("finishesItself")}")
            while ("/stuck" !in seen) {
                assertEquals("true", call("ping").text("ok"))
                assertEquals("running", call("browser.status").result().getValue("session").jsonObject.text("state"))
                Thread.sleep(20)
            }
            assertEquals("cancelled", call("browser.cancel", """{"id":${session.text("id")}}""").result().text("state"))
        } finally {
            runtime.close()
        }
    }
}
