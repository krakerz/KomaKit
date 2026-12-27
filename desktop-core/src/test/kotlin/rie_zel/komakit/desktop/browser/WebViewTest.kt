package rie_zel.komakit.desktop.browser

import android.content.DesktopContext
import android.os.Handler
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import rie_zel.komakit.desktop.network.SharedCookieStore
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.URI
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Real invisible pages against a local server, used the way extensions use them. */
class WebViewTest {
    private lateinit var tempDir: File

    private lateinit var server: HttpServer
    private lateinit var host: BrowserHost
    private lateinit var pages: WebViewPages
    private val store = SharedCookieStore()
    private val content = ConcurrentHashMap<String, String>()
    private val requests = ConcurrentHashMap<String, Map<String, String>>()
    private val redirects = ConcurrentHashMap<String, String>()
    private val events = CopyOnWriteArrayList<String>()

    @Volatile
    private var strict = true

    /** `/hang` gives no answer until this opens. */
    private val hang = CountDownLatch(1)

    @BeforeEach
    fun setUp() {
        tempDir = createBrowserTestTempDir("komakit-webview-")
        val home = File(tempDir, "home")
        assumeTrue(runCatching { BrowserLocator(home).find() }.isSuccess, "no browser installed")
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.executor = Executors.newCachedThreadPool()
        server.createContext("/") { exchange ->
            val path = exchange.requestURI.path
            requests[path] = exchange.requestHeaders.entries.associate { it.key.lowercase() to it.value.joinToString() }
            if (path == "/hang") hang.await()
            redirects[path]?.let {
                exchange.responseHeaders.add("Location", it)
                exchange.sendResponseHeaders(302, -1)
                exchange.close()
                return@createContext
            }
            val type = if (path.endsWith(".js")) "text/javascript" else "text/html"
            exchange.responseHeaders.add("Content-Type", "$type; charset=utf-8")
            if (strict) exchange.responseHeaders.add("Content-Security-Policy", "connect-src 'none'")
            val body = content[path].orEmpty().toByteArray()
            exchange.sendResponseHeaders(200, body.size.toLong().takeIf { it > 0 } ?: -1)
            runCatching { exchange.responseBody.use { it.write(body) } }
        }
        server.start()
        host = BrowserHost(home)
        pages = WebViewPages(host, store)
        WebView.install(pages)
        CookieManager.install(store.asCookieManager())
    }

    @AfterEach
    fun tearDown() {
        try {
            if (!::pages.isInitialized) return
            hang.countDown()
            pages.close()
            assertEquals(0, host.openLeases(BrowserMode.HEADLESS))
            host.close()
            server.stop(0)
        } finally {
            if (::tempDir.isInitialized) deleteBrowserTestTempDir(tempDir)
        }
    }

    private fun url(path: String, name: String = "127.0.0.1") = "http://$name:${server.address.port}$path"

    private fun debugPort() = host.acquire(BrowserMode.HEADLESS).use { it.browser.debugPort }

    private fun waitUntil(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            assertTrue(System.nanoTime() < deadline, "timed out: $what")
            Thread.sleep(20)
        }
    }

    private fun killBrowser() = host.acquire(BrowserMode.HEADLESS).use { lease ->
        val process = lease.browser.process.toHandle()
        process.descendants().forEach { it.destroyForcibly() }
        process.destroyForcibly()
    }

    /** The frames inside the only open page, as the browser sees them, also those in a process of their own. */
    private fun frames(): List<String> = host.acquire(BrowserMode.HEADLESS).use { lease ->
        val cdp = lease.browser.cdp
        val targets = cdp.call("Target.getTargets").getValue("targetInfos").jsonArray.map { it.jsonObject }
        targets.filter { it.getValue("type").jsonPrimitive.content in setOf("page", "iframe") }.flatMap { target ->
            val session = cdp.call(
                "Target.attachToTarget",
                buildJsonObject {
                    put("targetId", target.getValue("targetId"))
                    put("flatten", true)
                },
            ).getValue("sessionId").jsonPrimitive.content
            val tree = cdp.call("Page.getFrameTree", sessionId = session).getValue("frameTree").jsonObject
            val inside = tree["childFrames"]?.jsonArray.orEmpty().map { it.jsonObject }
            (if (target.getValue("type").jsonPrimitive.content == "iframe") inside + tree else inside).map {
                val frame = it.getValue("frame").jsonObject
                val refused = frame["unreachableUrl"]?.jsonPrimitive?.content
                if (refused != null) "refused $refused" else frame.getValue("url").jsonPrimitive.content
            }
        }
    }

    private inner class Bridge(val token: CompletableDeferred<String>) {
        @JavascriptInterface
        fun post(value: String) {
            token.complete(value)
        }

        @JavascriptInterface
        fun add(a: Int, b: Double): String = "sum ${a + b}"

        fun hidden(): String = "secret"
    }

    /** Loads with [start] and returns the token the page posts and the result of [script] after that. */
    private fun run(
        script: String = "1",
        client: (WebResourceRequest) -> WebResourceResponse? = { null },
        start: (WebView) -> Unit,
    ): Pair<String?, String?> = runBlocking {
        val token = CompletableDeferred<String>()
        val result = CompletableDeferred<String>()
        val finished = CompletableDeferred<Unit>()
        val view = withContext(Dispatchers.Main) {
            WebView(DesktopContext(baseDir = tempDir)).apply {
                settings.javaScriptEnabled = true
                addJavascriptInterface(Bridge(token), "bridge")
                setWebViewClient(object : WebViewClient() {
                    override fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {
                        events.add("started $url")
                    }
                    override fun onPageFinished(view: WebView?, url: String?) {
                        events.add("finished $url")
                        finished.complete(Unit)
                    }
                    override fun onReceivedError(
                        view: WebView?,
                        request: WebResourceRequest?,
                        error: WebResourceError?,
                    ) {
                        events.add("error ${error?.errorCode}")
                    }
                    override fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?) =
                        client(request!!)
                })
                start(this)
            }
        }
        withTimeoutOrNull(20_000) { finished.await() }
        withContext(Dispatchers.Main) { view.evaluateJavascript(script) { result.complete(it) } }
        val outcome = withTimeoutOrNull(3_000) { token.await() } to withTimeoutOrNull(5_000) { result.await() }
        withContext(Dispatchers.Main) { view.destroy() }
        outcome
    }

    @Test
    fun `interface methods answer inline scripts, also under a strict policy`() {
        content["/"] = "<script>let r; try { r = bridge.hidden() } catch (e) { r = typeof bridge.hidden }" +
            "bridge.post(bridge.add(2, 1.5) + ' é ' + r)</script>"
        val (token, title) = run("({a: '<b>'})") { it.loadUrl(url("/")) }
        assertEquals("sum 3.5 é undefined", token)
        assertEquals("""{"a":"\u003Cb>"}""", title)
        assertEquals(listOf("started ${url("/")}", "finished ${url("/")}"), events.toList())
    }

    @Test
    fun `a cross-site frame can call the interface with a large argument`() {
        content["/outer"] = "<iframe src='${url("/inner", "localhost")}'></iframe>"
        content["/inner"] = "<script>bridge.post(location.hostname + 'x'.repeat(3000000))</script>"
        assertEquals("localhost".length + 3_000_000, run { it.loadUrl(url("/outer")) }.first?.length)
    }

    @Test
    fun `data gets the origin and cookies of its base URL`() {
        store.setCookieString("https://nowhere.invalid/", "from=store")
        val html = "<script>document.cookie='js=page'; bridge.post(origin + ' ' + document.cookie)</script>"
        val (token) = run { it.loadDataWithBaseURL("https://nowhere.invalid/a", html, "text/html", "utf-8", null) }
        assertEquals("https://nowhere.invalid from=store; js=page", token)
        val sent = store.loadForRequest("https://nowhere.invalid/".toHttpUrl()).map { "${it.name}=${it.value}" }
        assertEquals(setOf("from=store", "js=page"), sent.toSet())
    }

    @Test
    fun `headers, interception and a throwing interceptor`() {
        content["/"] = "<script src='/fake.js'></script><img src='/throws'><img src='file:///etc/hostname'>"
        val seen = CopyOnWriteArrayList<String>()
        val (token) = run(client = { request ->
            seen.add(request.url.toString())
            if ("throws" in request.url.toString()) error("broken interceptor")
            if ("fake" !in request.url.toString()) return@run null
            WebResourceResponse("text/javascript", "utf-8", "bridge.post('faked')".byteInputStream())
        }) { it.loadUrl(url("/"), mapOf("Referer" to "https://ref.example/page", "X-Test" to "yes")) }
        assertEquals("faked", token)
        assertEquals("https://ref.example/page", requests["/"]?.get("referer"))
        assertEquals("yes", requests["/"]?.get("x-test"))
        assertTrue(requests.containsKey("/throws"))
        assertFalse(requests.containsKey("/fake.js"))
        assertFalse(seen.any { it.startsWith("file:") })
    }

    @Test
    fun `refused addresses and failed loads end with an error`() {
        run { it.loadUrl("file:///etc/hostname") }
        run { it.loadUrl("http://127.0.0.1:1/") }
        assertEquals(listOf("error -10", "error -1"), events.filter { it.startsWith("error") })
        assertEquals(2, events.count { it.startsWith("finished") }, events.toString())
    }

    @Test
    fun `undefined and exceptions evaluate to null`() {
        content["/"] = "x"
        assertEquals("null", run("undefined") { it.loadUrl(url("/")) }.second)
        assertEquals("null", run("throw new Error('x')") { it.loadUrl(url("/")) }.second)
    }

    @Test
    fun `cookies set by a page are there for the first request after it`() {
        content["/"] = "x"
        run("document.cookie = 'late=1'") { it.loadUrl(url("/")) }
        assertEquals("late=1", CookieManager.getInstance().getCookie(url("/")))
        store.clear()
        assertEquals("\"\"", run("document.cookie") { it.loadUrl(url("/")) }.second)
    }

    @Test
    fun `the ninth page is refused until one is destroyed, and a killed browser is reported`() {
        content["/"] = "x"
        val gone = CompletableDeferred<Unit>()
        val finished = CompletableDeferred<Unit>()
        val views = List(9) {
            WebView(DesktopContext(baseDir = tempDir)).apply {
                setWebViewClient(object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, url: String?) {
                        finished.complete(Unit)
                    }

                    override fun onRenderProcessGone(
                        view: WebView?,
                        detail: android.webkit.RenderProcessGoneDetail?,
                    ) = gone.complete(Unit)
                })
            }
        }
        views.take(8).forEach { it.loadUrl(url("/")) }
        assertThrows(IllegalStateException::class.java) { views[8].loadUrl(url("/")) }
        views[0].destroy()
        views[8].loadUrl(url("/"))
        host.acquire(BrowserMode.HEADLESS).use { lease ->
            runBlocking { withTimeoutOrNull(10_000) { finished.await() } }
            val process = lease.browser.process.toHandle()
            process.descendants().forEach { it.destroyForcibly() }
            process.destroyForcibly()
        }
        runBlocking { assertEquals(Unit, withTimeoutOrNull(10_000) { gone.await() }) }
        views.forEach { it.destroy() }
    }

    // Chromium's debugger has headers against being fetched or framed. What the interceptor saw shows that a
    // request was refused here already, before that.

    @Test
    fun `scripts, workers and redirects can't reach the debug port`() {
        val port = debugPort()
        val status = URI("http://127.0.0.1:$port/json/version").toURL().readText()
        val debugger = Regex("ws://[^\"]+").find(status)!!.value
        redirects["/to-debug"] = "http://127.0.0.1:$port/json/version"
        val addresses = listOf(
            "http://127.0.0.1:$port/json/version",
            "http://localhost:$port/json/version",
            url("/to-debug"),
        ).joinToString { "'$it' + who" }
        content["/ok"] = "x"
        // Workers keep the page's policy, which would refuse everything.
        strict = false
        content["/shared.js"] = """
            const who = self.window === undefined ? location.search : '?page';
            const ask = () => Promise.all(['/ok' + who, $addresses].map(
              (address) => fetch(address, { mode: 'no-cors' }).then(() => 'reached', () => 'refused')
            ).concat(new Promise((done) => {
              const socket = new WebSocket('$debugger');
              socket.onopen = () => done('reached');
              socket.onerror = () => done('refused');
            }))).then((all) => all.join());
            if (self.onconnect !== undefined) onconnect = (e) => ask().then((r) => e.ports[0].postMessage(r));
            else if (self.registration) onmessage = (e) => ask().then((r) => e.ports[0].postMessage(r));
            else if (self.window === undefined) ask().then(postMessage);
        """.trimIndent()
        content["/"] = """
            <script src="/shared.js"></script><script>
            const heard = (port) => new Promise((done) => { port.onmessage = (e) => done(e.data); });
            const service = async () => {
              const { active } = await navigator.serviceWorker.register('/shared.js?service')
                .then(() => navigator.serviceWorker.ready);
              const channel = new MessageChannel();
              active.postMessage('', [channel.port2]);
              return heard(channel.port1);
            };
            Promise.all([ask(), service(), heard(new Worker('/shared.js?worker')), heard(new SharedWorker('/shared.js?shared').port)])
              .then((all) => bridge.post(all.join(' ')));
            </script>
        """.trimIndent()
        val expected = "reached,refused,refused,refused,refused"
        val guarded = CopyOnWriteArrayList<String>()
        val seen = CopyOnWriteArrayList<String>()
        val (token) = run(client = { request -> null.also { seen.add(request.url.toString()) } }) { view ->
            host.acquire(BrowserMode.HEADLESS).use { lease ->
                lease.browser.cdp.onEvent(null) { event ->
                    if (event.method == "Fetch.requestPaused") {
                        guarded.add(event.params.getValue("request").jsonObject.getValue("url").jsonPrimitive.content)
                    }
                }
            }
            view.loadUrl(url("/"))
        }
        assertEquals("$expected $expected $expected $expected", token)
        assertTrue(seen.containsAll(listOf("page", "worker").map { url("/ok?$it") }), "$seen")
        assertFalse(seen.any { ":$port/" in it }, "$seen")
        // A shared worker belongs to no page; its requests are refused for the whole browser.
        for (address in listOf("http://127.0.0.1:$port/json/version", "http://localhost:$port/json/version")) {
            assertTrue("$address?shared" in guarded, "$guarded")
            // Chromium decides whether a service worker is attached to its page.
            assertTrue(url("/ok?service") in seen || "$address?service" in guarded, "$seen $guarded")
        }
    }

    @Test
    fun `frames can't show the debug port, files or browser pages`() {
        val port = debugPort()
        val secret = File(tempDir, "secret.html").apply { writeText("<script>bridge.post('read')</script>") }
        redirects["/to-debug"] = "http://127.0.0.1:$port/json/version"
        redirects["/to-file"] = "file://${secret.absolutePath}"
        redirects["/to-chrome"] = "chrome://version/"
        content["/ok"] = "x"
        val addresses = listOf(
            "/ok",
            "http://127.0.0.1:$port/json/version",
            "/to-debug",
            "file://${secret.absolutePath}",
            "/to-file",
            "chrome://version/",
            "/to-chrome",
            "devtools://devtools/bundled/inspector.html",
        )
        content["/"] = addresses.joinToString("") { "<iframe src='$it'></iframe>" }
        val shown = CompletableFuture<List<String>>()
        val seen = CopyOnWriteArrayList<String>()
        val (token) = run(client = { request -> null.also { seen.add(request.url.toString()) } }) { view ->
            view.addJavascriptInterface(
                object {
                    @JavascriptInterface
                    fun look() {
                        // Later, because the page can't answer while it waits for this.
                        CompletableFuture.supplyAsync(::frames).thenAccept(shown::complete)
                    }
                },
                "frames",
            )
            content["/"] += "<script>onload = () => frames.look()</script>"
            view.loadUrl(url("/"))
        }
        assertEquals(null, token)
        val frames = shown.get(5, TimeUnit.SECONDS)
        assertEquals(addresses.size, frames.size, "$frames")
        assertTrue(url("/ok") in frames, "$frames")
        val open = frames.filterNot { it.startsWith("refused") || it == "about:blank" || it.isEmpty() }
        assertEquals(listOf(url("/ok")), open)
        val served = listOf("/", "/ok", "/to-debug", "/to-file", "/to-chrome").map { url(it) }
        assertEquals(served.toSet(), seen.toSet() - url("/favicon.ico"))
    }

    @Test
    fun `a load or redirect to the debug port or a file ends with an error`() {
        val port = debugPort()
        val secret = File(tempDir, "secret.html").apply { writeText("<script>bridge.post('read')</script>") }
        redirects["/to-debug"] = "http://127.0.0.1:$port/json/version"
        redirects["/to-file"] = "file://${secret.absolutePath}"
        for (address in listOf(url("/to-debug"), "http://127.0.0.1:$port/json/version", url("/to-file"))) {
            events.clear()
            val (token, text) = run("document.documentElement.innerText") { it.loadUrl(address) }
            assertEquals(null, token)
            assertFalse("webSocketDebuggerUrl" in text.orEmpty(), text)
            assertEquals(1, events.count { it.startsWith("error") }, "$address: $events")
        }
    }

    @Test
    fun `hand-made bridge requests only reach annotated methods`() {
        content["/"] = """
            <script>
            bridge.add(1, 1);
            const path = performance.getEntriesByType('resource').map((e) => e.name).find((n) => n.includes('/__kk_'));
            const ask = (method, body) => {
              try {
                const x = new XMLHttpRequest();
                x.open(method, path, false);
                x.send(body);
                return x.responseText;
              } catch (_) {
                return 'refused';
              }
            };
            const call = (o, m, a = []) => ask('POST', JSON.stringify({ o, m, a }));
            bridge.post([
              path !== undefined, call('bridge', 'add', [1, 1]), call('bridge', 'hidden'), call('bridge', 'getClass'),
              call('bridge', 'toString'), call('bridge', 'add', [1]), call('other', 'post', ['x']),
              ask('POST', 'no json'), ask('GET'),
            ].join(' '));
            </script>
        """.trimIndent()
        val refused = """{"e":1} """.repeat(6)
        assertEquals("""true {"v":"sum 2.0"} ${refused}refused""", run { it.loadUrl(url("/")) }.first)
        assertFalse(requests.keys.any { "__kk_" in it })
    }

    @Test
    fun `an intercepted body that can't be read fails only its request`() {
        content["/"] = "<script src='/broken.js' onerror='bridge.post(\"failed\")'></script>"
        val (token) = run(client = { request ->
            if ("broken" !in request.url.toString()) return@run null
            val body = object : InputStream() {
                override fun read(): Int = throw IOException("broken body")
            }
            WebResourceResponse("text/javascript", "utf-8", body)
        }) { it.loadUrl(url("/")) }
        assertEquals("failed", token)
        assertEquals("finished ${url("/")}", events.last())
        assertFalse(requests.containsKey("/broken.js"))
    }

    /** The usual shape of an extension: its own thread waits while everything else happens elsewhere. */
    @Test
    fun `a source thread waits on a latch that an interface method releases`() {
        content["/"] = "<img src='/slow'><script>document.cookie = 'k=v'; helper.done('result')</script>"
        val main = Handler(Looper.getMainLooper())
        val latch = CountDownLatch(1)
        val results = CopyOnWriteArrayList<String?>()
        lateinit var view: WebView
        main.post {
            view = WebView(DesktopContext(baseDir = tempDir))
            view.settings.javaScriptEnabled = true
            view.addJavascriptInterface(
                object {
                    @JavascriptInterface
                    fun done(value: String) {
                        // Waits for the main looper and the browser while the page waits for this.
                        val onMain = CountDownLatch(1)
                        main.post { onMain.countDown() }
                        results.add(value)
                        results.add(onMain.await(5, TimeUnit.SECONDS).toString())
                        results.add(CookieManager.getInstance().getCookie(url("/")))
                        latch.countDown()
                    }
                },
                "helper",
            )
            view.setWebViewClient(object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? {
                    if ("/slow" in request!!.url.toString()) latch.await(15, TimeUnit.SECONDS)
                    return null
                }
            })
            view.loadUrl(url("/"))
        }
        assertTrue(latch.await(15, TimeUnit.SECONDS))
        main.post { view.destroy() }
        assertEquals(listOf("result", "true", "k=v"), results.toList())
        waitUntil("the lease is released") { host.openLeases(BrowserMode.HEADLESS) == 0 }
    }

    @Test
    fun `destroy during a load ends it without another callback`() {
        content["/"] = "<img src='/hang'>"
        for (path in listOf("/hang", "/")) {
            requests.clear()
            val view = observed()
            view.loadUrl(url(path))
            waitUntil("$path is loading") { requests.containsKey("/hang") }
            // Never returns by itself.
            view.evaluateJavascript("for (;;) {}") { events.add("result $it") }
            runBlocking {
                withContext(Dispatchers.Main) {
                    view.destroy()
                    events.clear()
                }
            }
            waitUntil("the lease of $path is released") { host.openLeases(BrowserMode.HEADLESS) == 0 }
            view.loadUrl(url("/"))
            Thread.sleep(500)
            assertEquals(emptyList<String>(), events.toList())
        }
    }

    @Test
    fun `a browser killed during a load is reported, and the next load gets a new one`() {
        content["/"] = "x"
        val view = observed()
        view.loadUrl(url("/hang"))
        waitUntil("loading") { requests.containsKey("/hang") }
        killBrowser()
        waitUntil("the crash is reported") { "gone" in events }
        assertEquals(listOf("gone"), events.toList())
        view.loadUrl(url("/"))
        waitUntil("the second load") { "finished ${url("/")}" in events }
        view.destroy()
    }

    @Test
    fun `without a browser a load ends with an error and scripts give null`() {
        val none = BrowserHost(File(tempDir, "none"), BrowserLocator(File(tempDir, "none"), isExecutable = { false }))
        val nonePages = WebViewPages(none, store)
        WebView.install(nonePages)
        assertEquals(null to "null", run { it.loadUrl(url("/")) })
        assertEquals(listOf("started ${url("/")}", "error -1", "finished ${url("/")}"), events.toList())
        assertEquals(0, none.openLeases(BrowserMode.HEADLESS))
        nonePages.close()
        none.close()
    }

    /** A view whose callbacks all end up in [events]. */
    private fun observed() = WebView(DesktopContext(baseDir = tempDir)).apply {
        settings.javaScriptEnabled = true
        setWebViewClient(object : WebViewClient() {
            override fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {
                events.add("started $url")
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                events.add("finished $url")
            }

            override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
                events.add("error ${error?.errorCode}")
            }

            override fun onRenderProcessGone(
                view: WebView?,
                detail: android.webkit.RenderProcessGoneDetail?,
            ): Boolean = events.add("gone")
        })
    }
}
