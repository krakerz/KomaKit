package rie_zel.komakit.desktop

import android.app.Application
import com.sun.net.httpserver.HttpServer
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.protobuf.ProtoBuf
import okhttp3.Request
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.extension.ChildFirstUrlClassLoader
import rie_zel.komakit.desktop.extension.DesktopExtensionLoader
import rie_zel.komakit.desktop.extension.LoadedExtension
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.File
import java.net.InetSocketAddress
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class SidecarHardeningTest {

    @TempDir
    lateinit var tempDir: File

    private lateinit var server: HttpServer
    private lateinit var runtime: DesktopRuntime

    @BeforeEach
    fun setUp() {
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        // /sized and /chunked answer 4096 bytes; anything else echoes its own path.
        server.createContext("/") { exchange ->
            val path = exchange.requestURI.path
            val body = if (path == "/sized" || path == "/chunked") ByteArray(4096) else path.toByteArray()
            exchange.sendResponseHeaders(200, if (path == "/chunked") 0L else body.size.toLong())
            runCatching { exchange.responseBody.use { it.write(body) } }
        }
        server.start()
        runtime = DesktopRuntime(File(tempDir, "home"))
    }

    @AfterEach
    fun tearDown() {
        server.stop(0)
        runtime.close()
    }

    private fun url(path: String) = "http://127.0.0.1:${server.address.port}$path"

    @Test
    fun `image over the cap is refused with and without Content-Length`() {
        for (path in listOf("/sized", "/chunked")) {
            val error = assertThrows(IllegalStateException::class.java) {
                runBlocking { runtime.fetchImage(url(path), cacheKey = path, maxBytes = 1024) }
            }
            assertTrue(error.message.orEmpty().contains("1024 bytes limit"), error.message)
        }
        assertEquals(emptyList<String>(), runtime.coverCacheDir.list()?.toList())
    }

    @Test
    fun `image at the cap is cached`() = runBlocking {
        assertEquals(4096L, runtime.fetchImage(url("/chunked"), maxBytes = 4096).length())
    }

    @Test
    fun `keys that sanitised to the same name get different files`() = runBlocking {
        val first = runtime.fetchImage(url("/one"), cacheKey = "a/b")
        val second = runtime.fetchImage(url("/two"), cacheKey = "a_b")
        assertNotEquals(first, second)
        assertArrayEquals("/one".toByteArray(), first.readBytes())
        assertArrayEquals("/two".toByteArray(), second.readBytes())
        assertEquals(2, runtime.coverCacheDir.list()?.size)
    }

    @Test
    fun `a page is requested by its source, which also looks up a missing address`() = runBlocking {
        server.createContext("/referer") { exchange ->
            val body = exchange.requestHeaders.getFirst("Referer").orEmpty().toByteArray()
            exchange.sendResponseHeaders(200, body.size.toLong())
            exchange.responseBody.use { it.write(body) }
        }
        val source = object : HttpSource() {
            override val name = "Test"
            override val lang = "en"
            override val baseUrl = url("")
            override val supportsLatest = false
            override val client = runtime.networkHelper.client
            override suspend fun getImageUrl(page: Page): String = url("/referer")
            override fun imageRequest(page: Page): Request =
                GET(page.imageUrl!!, headersBuilder().set("Referer", page.url).build())
        }
        val file = runtime.fetchImage("", source = source, cacheKey = "page", page = Page(0, url = url("/chapter/1")))
        assertEquals(url("/chapter/1"), file.readText())
    }

    @Test
    fun `a closed runtime leaves no open cache behind`() {
        runtime.close()
        assertTrue(runtime.networkHelper.client.cache!!.isClosed)
    }

    @Test
    fun `plain http extension download is refused`() {
        val error = assertThrows(IllegalArgumentException::class.java) {
            dispatch(mutableMapOf(), "ext.install_url", "url" to "http://example.org/x.apk")
        }
        assertTrue(error.message.orEmpty().contains("https"), error.message)
    }

    @Test
    fun `failed local download leaves no file behind`() {
        assertThrows(Exception::class.java) {
            dispatch(mutableMapOf(), "ext.install_url", "url" to url("/not-an-apk"))
        }
        assertEquals(emptyList<String>(), File(runtime.homeDir, "downloads").list()?.toList())
    }

    @Test
    fun `uninstall closes the extension class loader`() {
        val loader = resourceLoader()
        assertNotNull(loader.findResource(RESOURCE))
        val meta = ApkMetadata("a.b", "A", "1.4.1", 1L, "abc", listOf("sig"), emptyList(), emptyMap(), emptyList())
        val loaded = mutableMapOf(
            "a.b" to LoadedExtension(meta, "A", 1.4, false, emptyList<Source>(), loader, false, 0L),
        )

        dispatch(loaded, "ext.uninstall", "packageName" to "a.b")

        assertTrue(loaded.isEmpty())
        assertNull(loader.findResource(RESOURCE))
    }

    @Test
    fun `unload closes the extension class loader`() {
        val loader = resourceLoader()
        assertNotNull(loader.findResource(RESOURCE))
        val meta = ApkMetadata("a.b", "A", "1.4.1", 1L, "abc", listOf("sig"), emptyList(), emptyMap(), emptyList())
        val loaded = mutableMapOf(
            "a.b" to LoadedExtension(meta, "A", 1.4, false, emptyList<Source>(), loader, false, 0L),
        )

        dispatch(loaded, "ext.unload", "packageName" to "a.b")

        assertTrue(loaded.isEmpty())
        assertNull(loader.findResource(RESOURCE))
    }

    @Test
    fun `source calls refuse to lazy-load an unloaded extension`() {
        val fakeApk = File(tempDir, "untrusted.apk").apply { writeBytes(byteArrayOf(1, 2, 3)) }
        val loaded = mutableMapOf<String, LoadedExtension>()
        val apkByPkg = mutableMapOf("untrusted.ext" to fakeApk)
        val error = assertThrows(IllegalStateException::class.java) {
            runBlocking {
                SidecarServer.dispatch(
                    runtime,
                    loaded,
                    apkByPkg,
                    "ext.chapters",
                    buildJsonObject {
                        put("packageName", "untrusted.ext")
                        put("sourceId", "1")
                        put("mangaUrl", "/m/1")
                    },
                )
            }
        }
        assertTrue(error.message.orEmpty().contains("not loaded"), error.message)
        assertTrue(loaded.isEmpty())
    }

    @Test
    fun `failed source instantiation closes the class loader`() {
        val loader = resourceLoader()
        assertThrows(ClassNotFoundException::class.java) {
            DesktopExtensionLoader.instantiateSources(loader, ".Missing", "a.b")
        }
        assertNull(loader.findResource(RESOURCE))
    }

    private fun dispatch(loaded: MutableMap<String, LoadedExtension>, method: String, param: Pair<String, String>) =
        runBlocking {
            SidecarServer.dispatch(
                runtime,
                loaded,
                mutableMapOf(),
                method,
                buildJsonObject { put(param.first, param.second) },
            )
        }

    private fun resourceLoader(): ChildFirstUrlClassLoader {
        val jar = File(tempDir, "res.jar")
        ZipOutputStream(jar.outputStream()).use {
            it.putNextEntry(ZipEntry(RESOURCE))
            it.closeEntry()
        }
        return ChildFirstUrlClassLoader(arrayOf(jar.toURI().toURL()), javaClass.classLoader)
    }

    private companion object {
        const val RESOURCE = "marker.txt"
    }

    /** All types the published extensions request through Injekt, which throws for one it doesn't know. */
    @Test
    fun `the app objects that extensions ask for are registered`() {
        listOf(Injekt.get<Application>(), Injekt.get<Json>(), Injekt.get<NetworkHelper>(), Injekt.get<ProtoBuf>())
            .forEach(::assertNotNull)
    }
}
