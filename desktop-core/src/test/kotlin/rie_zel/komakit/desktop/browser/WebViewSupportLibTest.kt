package rie_zel.komakit.desktop.browser

import android.content.DesktopContext
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.MotionEvent
import android.webkit.CookieManager
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.chromium.support_lib_glue.WebViewProfiles
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import rie_zel.komakit.desktop.network.SharedCookieStore
import java.io.File
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Proxy
import java.net.InetSocketAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** Headless Chromium integration tests for `org.chromium.support_lib_glue`. */
class WebViewSupportLibTest {
    private interface Factory {
        fun createWebView(webView: WebView): InvocationHandler
        fun getWebkitToCompatConverter(): InvocationHandler
    }

    private interface Converter {
        fun convertSettings(settings: WebSettings): InvocationHandler
    }

    private interface SettingsCompat {
        fun setUserAgentMetadataFromMap(map: Map<String, Any>)
    }

    private interface Provider {
        fun getProfile(): InvocationHandler
        fun addJavaScriptOnEvent(
            script: String,
            allowedOriginRules: Array<String>,
            event: Int,
            worldName: String,
        ): InvocationHandler
        fun addWebMessageListener(
            jsObjectName: String,
            allowedOriginRules: Array<String>,
            listener: InvocationHandler,
            worldName: String,
        )
    }

    private interface Profile {
        fun addOriginMatchedHeader(headerName: String, headerValue: String, originRules: Set<String>)
    }

    private interface WebMessage {
        fun getMessagePayload(): InvocationHandler
    }

    private interface WebMessagePayload {
        fun getType(): Int
        fun getAsString(): String
    }

    private interface JsReplyProxy {
        fun executeJavaScript(script: String, callback: InvocationHandler)
    }

    private inline fun <reified T> proxy(handler: InvocationHandler): T =
        Proxy.newProxyInstance(T::class.java.classLoader, arrayOf(T::class.java), handler) as T

    private lateinit var tempDir: File
    private lateinit var server: HttpServer
    private lateinit var otherServer: HttpServer
    private lateinit var host: BrowserHost
    private lateinit var pages: WebViewPages
    private val store = SharedCookieStore()
    private val content = ConcurrentHashMap<String, String>()
    private val requests = ConcurrentHashMap<String, Map<String, String>>()
    private val otherRequests = ConcurrentHashMap<String, Map<String, String>>()

    @BeforeEach
    fun setUp() {
        WebViewProfiles.clearAllForTesting()
        tempDir = createBrowserTestTempDir("komakit-supportlib-")
        val home = File(tempDir, "home")
        assumeTrue(runCatching { BrowserLocator(home).find() }.isSuccess, "no browser installed")
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0).apply {
            executor = Executors.newCachedThreadPool()
            createContext("/") { exchange ->
                val path = exchange.requestURI.path
                requests[path] = exchange.requestHeaders.entries.associate {
                    it.key.lowercase() to it.value.joinToString()
                }
                exchange.responseHeaders.add("Content-Type", "text/html; charset=utf-8")
                val body = content[path].orEmpty().toByteArray()
                exchange.sendResponseHeaders(200, body.size.toLong().takeIf { it > 0 } ?: -1)
                runCatching { exchange.responseBody.use { it.write(body) } }
            }
            start()
        }
        otherServer = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0).apply {
            executor = Executors.newCachedThreadPool()
            createContext("/") { exchange ->
                val path = exchange.requestURI.path
                otherRequests[path] = exchange.requestHeaders.entries.associate {
                    it.key.lowercase() to it.value.joinToString()
                }
                exchange.responseHeaders.add("Content-Type", "text/html; charset=utf-8")
                val body = "<html><body>other</body></html>".toByteArray()
                exchange.sendResponseHeaders(200, body.size.toLong())
                runCatching { exchange.responseBody.use { it.write(body) } }
            }
            start()
        }
        host = BrowserHost(home)
        pages = WebViewPages(host, store)
        WebView.install(pages)
        CookieManager.install(store.asCookieManager())
    }

    @AfterEach
    fun tearDown() {
        try {
            WebViewProfiles.clearAllForTesting()
            if (::pages.isInitialized) {
                pages.close()
                host.close()
            }
            if (::server.isInitialized) server.stop(0)
            if (::otherServer.isInitialized) otherServer.stop(0)
        } finally {
            if (::tempDir.isInitialized) deleteBrowserTestTempDir(tempDir)
        }
    }

    private fun factory(): Factory {
        val cls = Class.forName(
            "org.chromium.support_lib_glue.SupportLibReflectionUtil",
            false,
            WebView.getWebViewClassLoader(),
        )
        val handler = cls.getDeclaredMethod("createWebViewProviderFactory").invoke(null) as InvocationHandler
        return proxy(handler)
    }

    @Test
    fun `user agent metadata and origin matched headers apply correctly`() = runBlocking {
        val mainOrigin = "http://127.0.0.1:${server.address.port}"
        val otherUrl = "http://127.0.0.1:${otherServer.address.port}/check"
        content["/page"] = "<!doctype html><html><head><title>Meta</title></head><body>ok</body></html>"

        val finished = CompletableDeferred<Unit>()
        val uaData = CompletableDeferred<String>()
        val otherFinished = CompletableDeferred<Unit>()
        var loadCount = 0

        val view = withContext(Dispatchers.Main) {
            WebView(DesktopContext(baseDir = tempDir)).apply {
                settings.javaScriptEnabled = true
                val f = factory()
                val settingsCompat = proxy<SettingsCompat>(
                    proxy<Converter>(f.getWebkitToCompatConverter()).convertSettings(settings),
                )
                settingsCompat.setUserAgentMetadataFromMap(
                    mapOf(
                        "BRAND_VERSION_LIST" to arrayOf(arrayOf("TestBrand", "146", "146.1.2.3")),
                        "FULL_VERSION" to "146.1.2.3",
                        "PLATFORM" to "TestOS",
                        "PLATFORM_VERSION" to "9.9.9",
                        "ARCHITECTURE" to "arm",
                        "MODEL" to "TestPhone",
                        "BITNESS" to 64,
                        "MOBILE" to true,
                    ),
                )
                val provider = proxy<Provider>(f.createWebView(this))
                val profile = proxy<Profile>(provider.getProfile())
                profile.addOriginMatchedHeader("X-Requested-With", "XMLHttpRequest", setOf(mainOrigin))
                setWebViewClient(object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, url: String?) {
                        loadCount++
                        if (loadCount == 1) finished.complete(Unit) else otherFinished.complete(Unit)
                    }
                })
                loadUrl("$mainOrigin/page")
            }
        }

        assertNotNull(withTimeoutOrNull(20_000) { finished.await() })
        assertEquals("XMLHttpRequest", requests["/page"]?.get("x-requested-with"))

        val probeJs = """
            new Promise((resolve) => {
              navigator.userAgentData.getHighEntropyValues(['fullVersionList','platform','platformVersion','architecture','bitness','model'])
                .then(v => resolve(JSON.stringify({
                  brands: navigator.userAgentData.brands,
                  mobile: navigator.userAgentData.mobile,
                  platform: v.platform,
                  platformVersion: v.platformVersion,
                  architecture: v.architecture,
                  bitness: v.bitness,
                  model: v.model,
                  fullVersionList: v.fullVersionList
                })));
            })
        """.trimIndent()
        // Wait briefly for promise via a page script storing result.
        withContext(Dispatchers.Main) {
            view.evaluateJavascript(
                "window.__uaRes = null; ($probeJs).then(r => window.__uaRes = r);",
            ) {}
        }
        val deadline = System.nanoTime() + 5_000_000_000L
        while (System.nanoTime() < deadline) {
            val got = CompletableDeferred<String>()
            withContext(Dispatchers.Main) { view.evaluateJavascript("window.__uaRes") { got.complete(it) } }
            val raw = withTimeoutOrNull(2_000) { got.await() }
            if (raw != null && raw != "null") {
                uaData.complete(raw)
                break
            }
            Thread.sleep(50)
        }
        val rawJson = withTimeoutOrNull(5_000) { uaData.await() }
        assertNotNull(rawJson, "navigator.userAgentData did not resolve")
        val decoded = Json.parseToJsonElement(Json.decodeFromString<String>(rawJson!!)).jsonObject
        assertEquals("TestOS", decoded["platform"]?.jsonPrimitive?.content)
        assertEquals("9.9.9", decoded["platformVersion"]?.jsonPrimitive?.content)
        assertEquals("arm", decoded["architecture"]?.jsonPrimitive?.content)
        assertEquals("64", decoded["bitness"]?.jsonPrimitive?.content)
        assertEquals("TestPhone", decoded["model"]?.jsonPrimitive?.content)
        assertTrue(decoded["brands"].toString().contains("TestBrand"))
        assertTrue(decoded["fullVersionList"].toString().contains("146.1.2.3"))

        withContext(Dispatchers.Main) { view.loadUrl(otherUrl) }
        assertNotNull(withTimeoutOrNull(20_000) { otherFinished.await() })
        assertNull(otherRequests["/check"]?.get("x-requested-with"))

        withContext(Dispatchers.Main) { view.destroy() }
    }

    @Test
    fun `isolated world web message listener and executeJavaScript stay isolated from main world`() = runBlocking {
        val pageUrl = "http://127.0.0.1:${server.address.port}/iso"
        content["/iso"] =
            "<!doctype html><html><head><title>IsoTitle</title>" +
            "<script>window.secret = 'page-world';</script></head><body>ok</body></html>"

        val finished = CompletableDeferred<Unit>()
        val msgReceived = CompletableDeferred<String>()
        val replyJson = CompletableDeferred<String?>()
        val mainCheck = CompletableDeferred<String>()

        val listener = InvocationHandler { _, method, args ->
            if (method.name == "onPostMessage") {
                val msg = proxy<WebMessage>(args[1] as InvocationHandler)
                val payload = proxy<WebMessagePayload>(msg.getMessagePayload())
                msgReceived.complete(payload.getAsString())
                val replyProxy = proxy<JsReplyProxy>(args[4] as InvocationHandler)
                val cb = InvocationHandler { _, cbMethod, cbArgs ->
                    when (cbMethod.name) {
                        "onSuccess" -> replyJson.complete(cbArgs?.getOrNull(0) as? String)
                        "onFailure" -> replyJson.complete("ERR:${cbArgs?.getOrNull(0)}")
                    }
                    null
                }
                replyProxy.executeJavaScript(
                    "({ iso: window.isolatedSecret, main: window.secret, dom: document.title })",
                    cb,
                )
            }
            null
        }

        val view = withContext(Dispatchers.Main) {
            WebView(DesktopContext(baseDir = tempDir)).apply {
                settings.javaScriptEnabled = true
                val provider = proxy<Provider>(factory().createWebView(this))
                provider.addWebMessageListener("procomicReader", arrayOf("*"), listener, "procomic")
                provider.addJavaScriptOnEvent(
                    "window.isolatedSecret = 'iso-42'; procomicReader.postMessage('ready');",
                    arrayOf("*"),
                    0,
                    "procomic",
                )
                setWebViewClient(object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, url: String?) {
                        finished.complete(Unit)
                    }
                })
                loadUrl(pageUrl)
            }
        }

        assertNotNull(withTimeoutOrNull(20_000) { finished.await() })
        assertEquals("ready", withTimeoutOrNull(5_000) { msgReceived.await() })
        val reply = withTimeoutOrNull(5_000) { replyJson.await() }
        assertNotNull(reply)
        val obj = Json.parseToJsonElement(reply!!).jsonObject
        assertEquals("iso-42", obj["iso"]?.jsonPrimitive?.content)
        assertNull(obj["main"])
        assertEquals("IsoTitle", obj["dom"]?.jsonPrimitive?.content)

        withContext(Dispatchers.Main) {
            view.evaluateJavascript(
                "typeof window.procomicReader + ':' + typeof window.isolatedSecret",
            ) { mainCheck.complete(it) }
        }
        assertEquals("\"undefined:undefined\"", withTimeoutOrNull(5_000) { mainCheck.await() })

        withContext(Dispatchers.Main) { view.destroy() }
    }

    @Test
    fun `motion event stores fields and defensively copies pointer arrays`() {
        val simple = MotionEvent.obtain(100L, 120L, MotionEvent.ACTION_DOWN, 42.5f, 99.25f, 0)
        assertEquals(MotionEvent.ACTION_DOWN, simple.getAction())
        assertEquals(MotionEvent.ACTION_DOWN, simple.getActionMasked())
        assertEquals(100L, simple.getDownTime())
        assertEquals(120L, simple.getEventTime())
        assertEquals(1, simple.getPointerCount())
        assertEquals(0, simple.getPointerId(0))
        assertEquals(42.5f, simple.getX())
        assertEquals(99.25f, simple.getY())

        val props = arrayOf(
            MotionEvent.PointerProperties().apply {
                id = 7
                toolType = MotionEvent.TOOL_TYPE_FINGER
            },
        )
        val coords = arrayOf(
            MotionEvent.PointerCoords().apply {
                x = 1100f
                y = 700f
                pressure = 0.4f
                size = 0.04f
            },
        )
        val full = MotionEvent.obtain(
            downTime = 200L,
            eventTime = 250L,
            action = MotionEvent.ACTION_DOWN,
            pointerCount = 1,
            pointerProperties = props,
            pointerCoords = coords,
            metaState = 0,
            buttonState = 0,
            xPrecision = 1f,
            yPrecision = 1f,
            deviceId = 0,
            edgeFlags = 0,
            source = 4098,
            flags = 0,
        )
        // Mutate caller arrays after obtain to verify defensive copying.
        props[0].id = 99
        coords[0].x = -1f
        coords[0].y = -2f
        coords[0].pressure = 0f

        assertEquals(MotionEvent.ACTION_DOWN, full.getAction())
        assertEquals(200L, full.getDownTime())
        assertEquals(250L, full.getEventTime())
        assertEquals(1, full.getPointerCount())
        assertEquals(7, full.getPointerId(0))
        assertEquals(1100f, full.getX(0))
        assertEquals(700f, full.getY(0))
        assertEquals(0.4f, full.getPressure(0))
    }

    @Test
    fun `dispatchTouchEvent forwards scaled touch to isolated world listener`() = runBlocking {
        val pageUrl = "http://127.0.0.1:${server.address.port}/touch"
        content["/touch"] = "<!doctype html><html><body><div style='width:100vw;height:100vh'>tap</div></body></html>"

        val finished = CompletableDeferred<Unit>()
        val readyMsg = CompletableDeferred<Unit>()
        val touchedResult = CompletableDeferred<String?>()
        val capturedReplyProxy = CompletableDeferred<JsReplyProxy>()

        val listener = InvocationHandler { _, method, args ->
            if (method.name == "onPostMessage") {
                val replyProxy = proxy<JsReplyProxy>(args[4] as InvocationHandler)
                capturedReplyProxy.complete(replyProxy)
                readyMsg.complete(Unit)
            }
            null
        }

        val view = withContext(Dispatchers.Main) {
            WebView(DesktopContext(baseDir = tempDir)).apply {
                settings.javaScriptEnabled = true
                layout(0, 0, 1920, 1080)
                // Smoke check that View.draw(Canvas) exists as required by ar.procomic.
                draw(Canvas(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)))
                val provider = proxy<Provider>(factory().createWebView(this))
                provider.addWebMessageListener("procomicReader", arrayOf("*"), listener, "procomic")
                provider.addJavaScriptOnEvent(
                    "window.touched = 0;" +
                        "addEventListener('touchstart', (e) => { window.touched = e.touches.length; }, { passive: true });" +
                        "procomicReader.postMessage('ready');",
                    arrayOf("*"),
                    0,
                    "procomic",
                )
                setWebViewClient(object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, url: String?) {
                        finished.complete(Unit)
                    }
                })
                loadUrl(pageUrl)
            }
        }

        assertNotNull(withTimeoutOrNull(20_000) { finished.await() })
        assertNotNull(withTimeoutOrNull(5_000) { readyMsg.await() })
        val replyProxy = withTimeoutOrNull(5_000) { capturedReplyProxy.await() }
        assertNotNull(replyProxy)

        val dispatched = withContext(Dispatchers.Main) {
            val props = arrayOf(
                MotionEvent.PointerProperties().apply {
                    id = 0
                    toolType = MotionEvent.TOOL_TYPE_FINGER
                },
            )
            val coords = arrayOf(
                MotionEvent.PointerCoords().apply {
                    x = 1100f
                    y = 700f
                    pressure = 0.4f
                    size = 0.04f
                },
            )
            val downTime = System.currentTimeMillis()
            val down = MotionEvent.obtain(
                downTime,
                downTime,
                MotionEvent.ACTION_DOWN,
                1,
                props,
                coords,
                0,
                0,
                1f,
                1f,
                0,
                0,
                4098,
                0,
            )
            val okDown = view.dispatchTouchEvent(down)
            down.recycle()

            val cancel = MotionEvent.obtain(
                downTime,
                downTime + 80L,
                MotionEvent.ACTION_CANCEL,
                1,
                props,
                coords,
                0,
                0,
                1f,
                1f,
                0,
                0,
                4098,
                0,
            )
            val okCancel = view.dispatchTouchEvent(cancel)
            cancel.recycle()
            okDown && okCancel
        }
        assertTrue(dispatched)

        val deadline = System.nanoTime() + 5_000_000_000L
        while (System.nanoTime() < deadline) {
            val attempt = CompletableDeferred<String?>()
            val cb = InvocationHandler { _, cbMethod, cbArgs ->
                when (cbMethod.name) {
                    "onSuccess" -> attempt.complete(cbArgs?.getOrNull(0) as? String)
                    "onFailure" -> attempt.complete("ERR:${cbArgs?.getOrNull(0)}")
                }
                null
            }
            replyProxy!!.executeJavaScript("window.touched", cb)
            val raw = withTimeoutOrNull(2_000) { attempt.await() }
            if (raw == "1") {
                touchedResult.complete(raw)
                break
            }
            Thread.sleep(50)
        }
        assertEquals("1", withTimeoutOrNull(5_000) { touchedResult.await() })

        withContext(Dispatchers.Main) { view.destroy() }
    }
}
