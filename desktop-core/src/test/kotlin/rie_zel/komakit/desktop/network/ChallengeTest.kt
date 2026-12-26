package rie_zel.komakit.desktop.network

import android.content.DesktopContext
import com.sun.net.httpserver.HttpServer
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import rie_zel.komakit.desktop.DesktopRuntime
import rie_zel.komakit.desktop.SidecarServer
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.extension.LoadedExtension
import java.io.File
import java.net.InetSocketAddress

class ChallengeTest {

    @TempDir
    lateinit var tempDir: File

    private lateinit var server: HttpServer
    private val clients = mutableListOf<OkHttpClient>()
    private val answers = mutableMapOf<String, Triple<Int, Map<String, String>, String>>()

    @Volatile
    private var lastHeaders = emptyMap<String, String>()

    @BeforeEach
    fun setUp() {
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            lastHeaders = exchange.requestHeaders.entries.associate { it.key.lowercase() to it.value.joinToString() }
            val (code, headers, body) = answers[exchange.requestURI.path] ?: Triple(200, emptyMap(), "ok")
            headers.forEach { (name, value) -> exchange.responseHeaders.add(name, value) }
            exchange.sendResponseHeaders(code, body.length.toLong())
            exchange.responseBody.use { it.write(body.toByteArray()) }
        }
        server.start()
    }

    @AfterEach
    fun tearDown() {
        server.stop(0)
        clients.forEach { it.cache?.close() }
    }

    private fun url(path: String) = "http://127.0.0.1:${server.address.port}$path"

    private fun answer(path: String, code: Int, vararg headers: Pair<String, String>, body: String = "body") {
        answers[path] = Triple(code, headers.toMap(), body)
    }

    private fun client(store: SharedCookieStore = SharedCookieStore()) =
        NetworkHelper(DesktopContext(baseDir = File(tempDir, "host")), store).client.also(clients::add)

    private fun OkHttpClient.code(path: String) =
        newCall(Request.Builder().url(url(path)).build()).execute().use { it.code }

    private fun OkHttpClient.challenge(request: Request.Builder) =
        assertThrows(ChallengeRequiredException::class.java) { newCall(request.build()).execute() }.challenge

    /** The library in every extension looks for these simple names in the default client. */
    @Test
    fun `the default client has the interceptors that extensions look for`() {
        val names = NetworkHelper(DesktopContext(baseDir = File(tempDir, "names"))).client.interceptors.map { it.javaClass.simpleName }
        assertEquals(listOf("UncaughtExceptionInterceptor", "UserAgentInterceptor", "CloudflareInterceptor"), names)
    }

    @Test
    fun `challenges are told apart from ordinary answers`() {
        val action = "x-amzn-waf-action"
        answer("/cf", 403, "cf-mitigated" to "challenge")
        answer("/old", 503, "Server" to "cloudflare", body = "<title>Just a moment...</title>")
        answer("/waf", 202, action to "challenge")
        answer("/waf405", 405, action to "challenge")
        answer("/captcha", 405, action to "captcha")
        answer("/moved", 302, "Location" to "/cf")
        val client = client()
        val expected = mapOf(
            "/cf" to ChallengeKind.CLOUDFLARE,
            "/old" to ChallengeKind.CLOUDFLARE,
            "/waf" to ChallengeKind.AWS_WAF,
            "/waf405" to ChallengeKind.AWS_WAF,
            "/captcha" to ChallengeKind.AWS_WAF_CAPTCHA,
        )
        for ((path, kind) in expected) {
            assertEquals(Challenge(url(path).toHttpUrl(), kind), client.challenge(Request.Builder().url(url(path))))
        }
        assertEquals(url("/cf"), client.challenge(Request.Builder().url(url("/moved"))).url.toString())
        val post = Request.Builder().url(url("/cf?q=1")).post("x".toRequestBody())
        assertEquals(url("/"), client.challenge(post).url.toString())

        answer("/403", 403)
        answer("/cf403", 403, "Server" to "cloudflare", body = "banned")
        answer("/202", 202)
        answer("/200", 200, action to "challenge")
        for (path in listOf("/403", "/cf403", "/202", "/200")) {
            assertEquals(path.takeLast(3).toInt(), client.code(path), path)
        }
    }

    @Test
    fun `a clearance cookie is sent with its own user agent`() {
        val file = File(tempDir, "cookies.json")
        val store = SharedCookieStore(file)
        store.merge(
            listOf(StoredCookie("cf_clearance", "a", "127.0.0.1", path = "/in", hostOnly = true, userAgent = "Window")),
        )
        val extension = client(store).newBuilder().addInterceptor { chain ->
            chain.proceed(
                chain.request().newBuilder().header("User-Agent", "Extension").header("Sec-CH-UA", "\"X\"").build(),
            )
        }.build()

        extension.code("/out")
        assertEquals("Extension", lastHeaders["user-agent"])
        assertEquals("\"X\"", lastHeaders["sec-ch-ua"])
        extension.code("/in")
        assertEquals("Window", lastHeaders["user-agent"])
        assertNull(lastHeaders["sec-ch-ua"])

        answer("/in/new", 200, "Set-Cookie" to "cf_clearance=b; Path=/in; Max-Age=3600")
        client(store).code("/in/new")
        client(SharedCookieStore(file)).code("/in")
        assertEquals("cf_clearance=b", lastHeaders["cookie"])
        assertEquals("Window", lastHeaders["user-agent"])
    }

    /** Asks for the page named by the manga's URL and hides why that failed, or carries on without it. */
    private inner class SwallowingSource(private val runtime: DesktopRuntime) : Source {
        override val id = 1L
        override val name = "S"
        override val supportsLatest = false
        override suspend fun getPopularManga(page: Int): MangasPage = error("unused")
        override suspend fun getLatestUpdates(page: Int): MangasPage = error("unused")
        override suspend fun getSearchManga(page: Int, query: String, filters: FilterList): MangasPage = error("unused")
        override suspend fun getPageList(chapter: SChapter): List<Page> = error("unused")
        override suspend fun getMangaUpdate(
            manga: SManga,
            chapters: List<SChapter>,
            fetchDetails: Boolean,
            fetchChapters: Boolean,
        ): SMangaUpdate {
            val path = manga.url.substringBefore('#')
            val code = runCatching { runtime.networkHelper.client.code(path) }.getOrDefault(0)
            check(code == 200 || manga.url.endsWith("#optional")) { "Nothing found" }
            return SMangaUpdate(manga, emptyList())
        }
    }

    @Test
    fun `the reply names a challenge the extension swallowed, but only its own`() {
        answer("/cf", 403, "cf-mitigated" to "challenge")
        answer("/404", 404)
        val runtime = DesktopRuntime(File(tempDir, "home"))
        try {
            val meta = ApkMetadata("a.b", "A", "1.4.1", 1L, "abc", listOf("sig"), emptyList(), emptyMap(), emptyList())
            val loaded = mutableMapOf(
                "a.b" to LoadedExtension(
                    meta,
                    "A",
                    1.4,
                    false,
                    listOf(SwallowingSource(runtime)),
                    javaClass.classLoader,
                    false,
                    0L,
                ),
            )
            fun details(path: String): JsonObject = SidecarServer.respond(
                runtime,
                loaded,
                mutableMapOf(),
                """{"id":7,"method":"ext.details","params":{"packageName":"a.b","mangaUrl":"$path","title":"T"}}""",
            )!!

            val reply = details("/cf")
            assertEquals("7", reply["id"]?.jsonPrimitive?.content)
            val challenge = reply.getValue("challenge").jsonObject.mapValues { it.value.jsonPrimitive.content }
            assertEquals(mapOf("url" to url("/cf"), "host" to "127.0.0.1", "kind" to "cloudflare"), challenge)
            assertTrue("needs a check in the browser" in reply.getValue("error").jsonPrimitive.content)

            val next = details("/404")
            assertNull(next["challenge"])
            assertEquals("IllegalStateException: Nothing found", next["error"]?.jsonPrimitive?.content)
            val optional = details("/cf#optional")
            assertEquals("true", optional["ok"]?.jsonPrimitive?.content)
            assertNull(optional["challenge"])
            assertNull(SidecarServer.respond(runtime, loaded, mutableMapOf(), "not json"))
        } finally {
            runtime.close()
        }
    }
}
