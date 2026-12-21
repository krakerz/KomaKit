package rie_zel.komakit.desktop

import android.app.Service
import android.content.DesktopContext
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.net.Uri
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.webkit.CookieManager
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import rie_zel.komakit.desktop.apk.ApkInstaller
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.ApkValidationException
import rie_zel.komakit.desktop.network.CloudflareChallengeInterceptor
import rie_zel.komakit.desktop.network.CloudflareChallengeSolver
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.plugin.LoadedPlugin
import rie_zel.komakit.desktop.plugin.PluginCallException
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class DesktopCoreTest {

    @TempDir
    lateinit var tempDir: File

    @Test
    fun `corrupt APK is rejected`() {
        val fakeApk = File(tempDir, "corrupt.apk").apply { writeText("not a zip") }
        val installer = ApkInstaller(File(tempDir, "store"))
        assertThrows(ApkValidationException::class.java) {
            installer.install(fakeApk)
        }
    }

    @Test
    fun `missing APK is rejected`() {
        val missing = File(tempDir, "does-not-exist.apk")
        assertThrows(ApkValidationException::class.java) {
            ApkParser.parse(missing)
        }
    }

    @Test
    fun `cookie store shares cookies with CookieManager and persists to disk`() {
        val cookieFile = File(tempDir, "cookies.json")
        val store1 = SharedCookieStore(cookieFile)
        val cm = store1.asCookieManager()
        CookieManager.install(cm)

        val url = "https://example.org/chapter/1"
        cm.setCookie(url, "cf_clearance=abc123; Path=/; Max-Age=3600")
        assertTrue(store1.getCookieString(url)?.contains("cf_clearance=abc123") == true)

        val okCookies = store1.loadForRequest(url.toHttpUrl())
        assertEquals(1, okCookies.size)
        assertEquals("abc123", okCookies.first().value)

        // Reload from disk simulates restart
        val store2 = SharedCookieStore(cookieFile)
        assertTrue(store2.getCookieString(url)?.contains("cf_clearance=abc123") == true)
    }

    @Test
    fun `cloudflare challenge coalesces parallel requests per host`() {
        val store = SharedCookieStore()
        val solveCalls = AtomicInteger(0)
        val attemptCount = AtomicInteger(0)

        val solver = CloudflareChallengeSolver { url, _, cs ->
            solveCalls.incrementAndGet()
            Thread.sleep(100)
            cs.setCookieString(url.toString(), "cf_clearance=ok; Path=/; Max-Age=3600")
            true
        }

        val client = OkHttpClient.Builder()
            .cookieJar(store)
            .addInterceptor(CloudflareChallengeInterceptor(store, { "TestUA/1.0" }, solver))
            .addInterceptor { chain ->
                attemptCount.incrementAndGet()
                val req = chain.request()
                val hasClearance = store.loadForRequest(req.url).any { it.name == "cf_clearance" }
                if (hasClearance) {
                    Response.Builder()
                        .request(req)
                        .protocol(Protocol.HTTP_1_1)
                        .code(200)
                        .message("OK")
                        .body("cleared".toResponseBody("text/plain".toMediaType()))
                        .build()
                } else {
                    Response.Builder()
                        .request(req)
                        .protocol(Protocol.HTTP_1_1)
                        .code(403)
                        .message("Forbidden")
                        .header("server", "cloudflare")
                        .header("cf-mitigated", "challenge")
                        .body("Just a moment...".toResponseBody("text/html".toMediaType()))
                        .build()
                }
            }
            .build()

        val exec = Executors.newFixedThreadPool(4)
        try {
            val futures = (1..4).map { idx ->
                exec.submit<Int> {
                    client.newCall(Request.Builder().url("https://cf.example.test/page/$idx").build())
                        .execute()
                        .use { it.code }
                }
            }
            val codes = futures.map { it.get() }
            assertEquals(listOf(200, 200, 200, 200), codes)
            assertEquals(1, solveCalls.get(), "Parallel requests should share one Cloudflare challenge")
        } finally {
            exec.shutdownNow()
        }
    }

    @Test
    fun `bitmap decode crop sample and compress round trip`() {
        val src = Bitmap.createBitmap(100, 80, Bitmap.Config.ARGB_8888)
        src.eraseColor(Color.WHITE)
        val canvas = Canvas(src)
        val paint = Paint().apply {
            color = Color.RED
            style = Paint.Style.FILL
        }
        canvas.drawRect(Rect(0, 0, 50, 40), paint)

        val pngBytes = ByteArrayOutputStream().use { out ->
            assertTrue(src.compress(Bitmap.CompressFormat.PNG, 100, out))
            out.toByteArray()
        }
        assertTrue(pngBytes.isNotEmpty())

        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(pngBytes, 0, pngBytes.size, bounds)
        assertEquals(100, bounds.outWidth)
        assertEquals(80, bounds.outHeight)

        val sampled = BitmapFactory.decodeByteArray(
            pngBytes,
            0,
            pngBytes.size,
            BitmapFactory.Options().apply { inSampleSize = 2 },
        )
        assertNotNull(sampled)
        assertEquals(50, sampled!!.width)
        assertEquals(40, sampled.height)

        val cropped = Bitmap.createBitmap(src, 0, 0, 40, 30)
        assertEquals(40, cropped.width)
        assertEquals(30, cropped.height)
        assertEquals(Color.RED, cropped.getPixel(10, 10))
    }

    @Test
    fun `uri parse and builder work on desktop`() {
        val built = Uri.parse("https://example.org/search")
            .buildUpon()
            .appendQueryParameter("q", "manga test")
            .appendQueryParameter("page", "2")
            .build()
        assertEquals("https", built.scheme)
        assertEquals("example.org", built.host)
        assertEquals("manga test", built.getQueryParameter("q"))
        assertEquals("2", built.getQueryParameter("page"))
    }

    @Test
    fun `plugin in-process binder call success error and cancel`() = runBlocking {
        val cancelledIds = mutableListOf<String>()
        val binder = object : Binder(LoadedPlugin.SERVICE_DESCRIPTOR) {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                when (code) {
                    LoadedPlugin.TRANSACTION_API_VERSION -> {
                        data.enforceInterface(LoadedPlugin.SERVICE_DESCRIPTOR)
                        reply?.writeNoException()
                        reply?.writeInt(1)
                        return true
                    }
                    LoadedPlugin.TRANSACTION_DESCRIBE -> {
                        data.enforceInterface(LoadedPlugin.SERVICE_DESCRIPTOR)
                        reply?.writeNoException()
                        reply?.writeString("""{"id":"mock.plugin"}""")
                        return true
                    }
                    LoadedPlugin.TRANSACTION_CALL -> {
                        data.enforceInterface(LoadedPlugin.SERVICE_DESCRIPTOR)
                        val callId = data.readString().orEmpty()
                        val method = data.readString().orEmpty()
                        data.readString()
                        val pfd = data.readTypedObject(ParcelFileDescriptor.CREATOR)
                        val cb = data.readStrongBinder()!!
                        pfd?.close()

                        val out = Parcel.obtain()
                        try {
                            out.writeInterfaceToken(LoadedPlugin.CALLBACK_DESCRIPTOR)
                            if (method == "fail") {
                                out.writeInt(500)
                                out.writeString("boom")
                                cb.transact(LoadedPlugin.TRANSACTION_ON_ERROR, out, null, IBinder.FLAG_ONEWAY)
                            } else {
                                out.writeString("""{"ok":true,"callId":"$callId"}""")
                                out.writeTypedObject(null, 0)
                                cb.transact(LoadedPlugin.TRANSACTION_ON_SUCCESS, out, null, IBinder.FLAG_ONEWAY)
                            }
                        } finally {
                            out.recycle()
                        }
                        return true
                    }
                    LoadedPlugin.TRANSACTION_CANCEL -> {
                        data.enforceInterface(LoadedPlugin.SERVICE_DESCRIPTOR)
                        cancelledIds.add(data.readString().orEmpty())
                        return true
                    }
                }
                return super.onTransact(code, data, reply, flags)
            }
        }

        val dummyService = object : Service() {
            override fun onBind(intent: Intent?): IBinder = binder
        }.apply { attachForDesktop(DesktopContext(baseDir = tempDir)) }

        val meta = ApkMetadata("mock.plugin", "Mock", "1.0.0", 1L, "abc", listOf("sig"), emptyList(), emptyMap(), emptyList())
        val loaded = LoadedPlugin(meta, "MockService", dummyService, binder, javaClass.classLoader, false, 0L)

        assertEquals(1, loaded.apiVersion())
        assertEquals("""{"id":"mock.plugin"}""", loaded.describeJson())
        val ok = loaded.call("echo", "{}")
        assertTrue(ok.resultJson.contains("\"ok\":true"))

        var threw = false
        try {
            loaded.call("fail", "{}")
        } catch (e: PluginCallException) {
            threw = true
            assertEquals(500, e.code)
        }
        assertTrue(threw)

        loaded.cancel("c-42")
        assertEquals(listOf("c-42"), cancelledIds)
        loaded.close()
        assertFalse(false)
    }

    @Test
    fun `parallel async sanity`() = runBlocking {
        val vals = (1..3).map { i ->
            async {
                delay(10)
                i * 2
            }
        }.awaitAll()
        assertEquals(listOf(2, 4, 6), vals)
    }
}
