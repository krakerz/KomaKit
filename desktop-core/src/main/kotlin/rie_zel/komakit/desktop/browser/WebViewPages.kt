package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import rie_zel.komakit.desktop.network.CLEARANCE_COOKIES
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.network.StoredCookie
import java.io.Closeable
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/**
 * The invisible pages of all extensions. They share one browser context, which is kept in memory only and has
 * nothing in common with the profile of the windows the user sees.
 */
class WebViewPages(
    private val host: BrowserHost,
    internal val cookies: SharedCookieStore,
    private val idleTimeout: Duration = 5.minutes,
) : Closeable {
    /** A closed page stays here until the browser has let go of it. */
    private val pages = CopyOnWriteArrayList<WebViewPage>()
    private val lock = Any()
    private val contextLock = Any()
    private var context: PageContext? = null
    private var watch: ScheduledFuture<*>? = null

    @Volatile
    private var closed = false

    val isClosed: Boolean get() = closed

    @Volatile
    private var lastUserAgent: String? = null

    /** The User-Agent of the browser, once one has run. */
    val userAgent: String? get() = lastUserAgent.takeIf { !closed }

    private val timer = ScheduledThreadPoolExecutor(1) { task ->
        Thread(task, "webview-watch").apply { isDaemon = true }
    }.apply { removeOnCancelPolicy = true }
    private val readers = Executors.newCachedThreadPool { task ->
        Thread(task, "webview-cookies").apply { isDaemon = true }
    }

    /** Doesn't start the browser yet; the page's first command does. */
    fun open(listener: WebViewPageListener): WebViewPage = synchronized(lock) {
        check(!closed) { "The browser pages are closed" }
        check(pages.count { !it.isClosed } < MAX_PAGES) { "Too many WebViews are open ($MAX_PAGES); destroy() one first" }
        val page = WebViewPage(this, listener)
        pages.add(page)
        if (watch == null) watch = timer.scheduleWithFixedDelay(::check, 1, 1, TimeUnit.SECONDS)
        page
    }

    /** Brings what the pages changed into the store. Waits at most two seconds. */
    fun pullCookies() {
        val page = pages.firstOrNull { it.isConnected } ?: return
        try {
            CompletableFuture.runAsync({ page.pullCookies() }, readers).get(PULL_WAIT_SECONDS, TimeUnit.SECONDS)
        } catch (_: TimeoutException) {
            System.err.println("WebView: reading the browser's cookies took too long")
        } catch (_: ExecutionException) {
            // Reported by the page.
        } catch (_: RejectedExecutionException) {
            // Closed meanwhile.
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
    }

    override fun close() {
        val open = synchronized(lock) {
            closed = true
            timer.shutdownNow()
            pages.toList()
        }
        open.forEach { it.close() }
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(CLOSE_WAIT_SECONDS)
        open.forEach { it.awaitClosed(deadline - System.nanoTime()) }
        readers.shutdown()
    }

    internal fun acquire(): BrowserHost.Lease = host.acquire(BrowserMode.HEADLESS)

    /** The shared context in [browser]; a restarted browser gets a new one. */
    internal fun contextIn(browser: BrowserProcess): PageContext = synchronized(contextLock) {
        context?.takeIf { it.browser === browser } ?: PageContext(browser, cookies).also {
            context = it
            lastUserAgent = browser.userAgent
        }
    }

    internal fun remove(page: WebViewPage) = synchronized(lock) {
        pages.remove(page)
        if (pages.isEmpty()) {
            watch?.cancel(false)
            watch = null
        }
    }

    private fun check() {
        for (page in pages) {
            runCatching { page.check(idleTimeout) }.onFailure { System.err.println("WebView: $it") }
        }
    }

    private companion object {
        const val MAX_PAGES = 8
        const val PULL_WAIT_SECONDS = 2L
        const val CLOSE_WAIT_SECONDS = 5L
    }
}

/** The browser context of all pages, and the exchange of its cookies with [store]. */
internal class PageContext(val browser: BrowserProcess, private val store: SharedCookieStore) {
    /** The store can't hold a host-only and a domain cookie of the same name, so they are one here too. */
    private data class Key(val name: String, val domain: String, val path: String)

    val id: String = browser.cdp.call("Target.createBrowserContext").getValue("browserContextId").jsonPrimitive.content

    /** The cookies as the context and the store had them after the last exchange. */
    private var inContext = emptyMap<Key, StoredCookie>()
    private var inStore = emptyMap<Key, StoredCookie>()

    init {
        browser.cdp.call(
            "Browser.setDownloadBehavior",
            buildJsonObject {
                put("behavior", "deny")
                put("browserContextId", id)
            },
        )
        // Pages opened by a page: nothing watches them, so they are closed.
        browser.cdp.onEvent(null) { event ->
            if (event.method != "Target.targetCreated") return@onEvent
            val target = event.params["targetInfo"]?.jsonObject ?: return@onEvent
            fun text(key: String) = target[key]?.jsonPrimitive?.contentOrNull
            if (text("browserContextId") == id && text("type") == "page" && text("openerId") != null) {
                browser.cdp.send("Target.closeTarget", buildJsonObject { put("targetId", text("targetId")) })
            }
        }
        browser.cdp.call("Target.setDiscoverTargets", buildJsonObject { put("discover", true) })
        guardDebugPort()
    }

    /**
     * Keeps the browser's debugger out of reach of shared workers too: they belong to no page, so no [WebViewPage]
     * sees their requests.
     */
    private fun guardDebugPort() {
        browser.cdp.onEvent(null) { event ->
            if (event.method != "Fetch.requestPaused") return@onEvent
            val request = event.params["requestId"] ?: return@onEvent
            val url = event.params["request"]?.jsonObject?.get("url")?.jsonPrimitive?.contentOrNull?.toHttpUrlOrNull()
            // The pattern also finds the port inside a query.
            val refused = url == null || url.port == browser.debugPort
            browser.cdp.send(
                if (refused) "Fetch.failRequest" else "Fetch.continueRequest",
                buildJsonObject {
                    put("requestId", request)
                    if (refused) put("errorReason", "BlockedByClient")
                },
            )
        }
        browser.cdp.call(
            "Fetch.enable",
            buildJsonObject {
                putJsonArray("patterns") { addJsonObject { put("urlPattern", "*:${browser.debugPort}/*") } }
            },
        )
    }

    /** Takes over what pages changed. If reading fails it throws, and the store stays as it is. */
    @Synchronized
    fun pull(userAgent: String) {
        take(read(), userAgent)
    }

    /** Makes the context's cookies those of the store. */
    @Synchronized
    fun push(userAgent: String) {
        val raw = read()
        take(raw, userAgent)
        val wanted = store.snapshot().associateBy { it.key() }
        val changed = wanted.filter { (key, cookie) -> inStore[key] != cookie }
        val dropped = raw.filter { cookie ->
            val stored = cdpToStored(cookie) ?: return@filter false
            val key = stored.key()
            key in inContext && (key !in wanted || changed[key]?.let { it.hostOnly != stored.hostOnly } == true)
        }
        if (changed.isEmpty() && dropped.isEmpty()) return
        write(dropped.map(::cdpDeletion))
        write(changed.values.map { it.toCdp() })
        // Read again: the browser refuses some cookies and shortens the life of others.
        inContext = convert(read())
        inStore = wanted
    }

    private fun take(raw: List<JsonObject>, userAgent: String) {
        val current = convert(raw)
        val changed = current.filter { (key, cookie) -> inContext[key] != cookie }.mapValues { (_, cookie) ->
            if (cookie.name in CLEARANCE_COOKIES) cookie.copy(userAgent = userAgent) else cookie
        }
        val gone = inContext.keys - current.keys
        if (changed.isNotEmpty() || gone.isNotEmpty()) {
            store.merge(changed.values.toList(), removed = gone.mapNotNull { inStore[it] })
        }
        inContext = current
        inStore = inStore - gone + changed
    }

    private fun read(): List<JsonObject> =
        browser.cdp.call("Storage.getCookies", buildJsonObject { put("browserContextId", id) })
            .getValue("cookies").jsonArray.map { it.jsonObject }

    private fun convert(raw: List<JsonObject>): Map<Key, StoredCookie> =
        raw.groupBy { cookie ->
            val domain = cookie["domain"]?.jsonPrimitive?.contentOrNull.orEmpty().removePrefix(".")
            "http://$domain/".toHttpUrlOrNull()?.let(::siteOf)
        }
            .flatMap { (site, list) -> if (site == null) emptyList() else siteCookies(list, site) }
            .sortedBy { it.hostOnly }
            .associateBy { it.key() }

    /** One command per cookie, because the browser refuses a whole list for one bad entry. */
    private fun write(params: List<JsonObject>) {
        val replies = params.map {
            browser.cdp.send(
                "Storage.setCookies",
                buildJsonObject {
                    put("browserContextId", id)
                    put("cookies", JsonArray(listOf(it)))
                },
            )
        }
        try {
            CompletableFuture.allOf(*replies.toTypedArray()).get(WRITE_TIMEOUT.inWholeSeconds, TimeUnit.SECONDS)
        } catch (_: ExecutionException) {
            // A refused cookie. A lost connection shows in the next call.
        }
    }

    private fun StoredCookie.key() = Key(name, domain.lowercase(), path)

    private companion object {
        val WRITE_TIMEOUT = 10.seconds
    }
}
