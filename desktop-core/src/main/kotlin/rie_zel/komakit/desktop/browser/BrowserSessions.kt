package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl
import rie_zel.komakit.desktop.network.CLEARANCE_COOKIES
import rie_zel.komakit.desktop.network.ChallengeKind
import rie_zel.komakit.desktop.network.SharedCookieStore
import rie_zel.komakit.desktop.network.StoredCookie
import java.io.Closeable
import java.io.IOException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.thread
import kotlin.concurrent.withLock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource

enum class SessionPurpose { CHALLENGE, SITE }

enum class SessionState { RUNNING, SOLVED, DONE, CANCELLED, TIMED_OUT, FAILED }

data class SessionInfo(
    val id: Long,
    val state: SessionState,
    val url: String,
    val host: String,
    val purpose: SessionPurpose,
    /** Ends by itself once the site is satisfied; otherwise the user says when, or closes the window. */
    val finishesItself: Boolean,
    val error: String?,
)

/**
 * A browser window for the user, one at a time: to pass a site's check or to log in. Its cookies for that site
 * end up in [cookies]. No method waits for the browser; a thread per session talks to it.
 */
class BrowserSessions(
    private val host: BrowserHost,
    private val cookies: SharedCookieStore,
    private val pollInterval: Duration = 1.seconds,
    private val challengeTimeout: Duration = 5.minutes,
    private val siteTimeout: Duration = 30.minutes,
) : Closeable {
    /** The variables are guarded by [lock]. */
    private class Session(val id: Long, val url: HttpUrl, val purpose: SessionPurpose, kind: ChallengeKind?) {
        val site = siteOf(url)

        /** The cookie that ends the session. A captcha's can exist before the captcha is solved. */
        val clearance = when (kind.takeIf { purpose == SessionPurpose.CHALLENGE }) {
            ChallengeKind.CLOUDFLARE -> "cf_clearance"
            ChallengeKind.AWS_WAF -> "aws-waf-token"
            ChallengeKind.AWS_WAF_CAPTCHA, null -> null
        }
        var state = SessionState.RUNNING
        var error: String? = null
        var windowRequested = false
        var finishRequested = false

        fun info() = SessionInfo(id, state, url.toString(), url.host, purpose, clearance != null, error)
    }

    /** Never held during a browser call. */
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private var session: Session? = null
    private var worker: Thread? = null
    private var closed = false

    /** Returns at once; for the same site and purpose it is the session that already runs. */
    fun open(url: HttpUrl, purpose: SessionPurpose, kind: ChallengeKind?): SessionInfo = lock.withLock {
        check(!closed) { "The browser sessions are closed" }
        val last = session
        if (last != null && last.state == SessionState.RUNNING) {
            if (last.purpose == purpose && last.site == siteOf(url)) return last.info()
            error("Finish or cancel the open browser window first")
        }
        val next = Session((last?.id ?: 0) + 1, url, purpose, kind)
        val previous = worker
        session = next
        worker = thread(isDaemon = true, name = "browser-session-${next.id}") { run(next, previous) }
        next.info()
    }

    /** The running session, or the last finished one. */
    fun current(): SessionInfo? = lock.withLock { session?.info() }

    /** Asks for the cookies as they are now and for the window to be closed. Null for an unknown [id]. */
    fun finish(id: Long): SessionInfo? = lock.withLock {
        val session = session?.takeIf { it.id == id } ?: return null
        session.finishRequested = true
        // Without a window there is nothing to take.
        if (!session.windowRequested) end(session, SessionState.DONE)
        changed.signalAll()
        session.info()
    }

    /** Ends the session without keeping anything; the window closes a moment later. Null for an unknown [id]. */
    fun cancel(id: Long): SessionInfo? = lock.withLock {
        val session = session?.takeIf { it.id == id } ?: return null
        end(session, SessionState.CANCELLED)
        session.info()
    }

    override fun close() {
        val last = lock.withLock {
            closed = true
            session?.let { end(it, SessionState.CANCELLED) }
            worker
        } ?: return
        last.interrupt()
        last.join(CLOSE_WAIT.inWholeMilliseconds)
    }

    /** The first end counts. [store] runs under the lock, so a cancelled session can't change the store. */
    private fun end(session: Session, state: SessionState, error: String? = null, store: () -> Unit = {}) =
        lock.withLock {
            if (session.state != SessionState.RUNNING) return@withLock
            try {
                store()
                session.error = error
                session.state = state
            } catch (e: Exception) {
                session.error = "Could not save the cookies: ${e.message}"
                session.state = SessionState.FAILED
            }
            changed.signalAll()
        }

    private fun run(session: Session, previous: Thread?) {
        try {
            // It may still be closing its window.
            previous?.join()
            if (lock.withLock { session.state != SessionState.RUNNING }) return
            host.acquire(BrowserMode.WINDOW).use { lease ->
                try {
                    show(session, lease.browser)
                } catch (e: IOException) {
                    throw if (lease.browser.isAlive) e else IOException("The browser was closed or stopped working", e)
                }
            }
        } catch (e: Throwable) {
            end(session, SessionState.FAILED, e.message ?: e.javaClass.simpleName)
        }
    }

    private fun show(session: Session, browser: BrowserProcess) {
        val cdp = browser.cdp
        val transfer = Transfer(session, browser)
        val others = pages(cdp)
        val proceed = lock.withLock {
            session.windowRequested = session.state == SessionState.RUNNING
            session.windowRequested
        }
        if (!proceed) return
        try {
            cdp.call(
                "Target.createTarget",
                buildJsonObject {
                    put("url", session.url.toString())
                    put("newWindow", true)
                },
            )
            watch(session, transfer) { (pages(cdp) - others).isNotEmpty() }
        } finally {
            // Everything new is from this session: a link opened in a tab doesn't always name its opener.
            runCatching {
                (pages(cdp) - others).forEach { id ->
                    runCatching { cdp.call("Target.closeTarget", buildJsonObject { put("targetId", id) }) }
                }
            }
        }
    }

    private fun watch(session: Session, transfer: Transfer, windowOpen: () -> Boolean) {
        val timeout = if (session.purpose == SessionPurpose.SITE) siteTimeout else challengeTimeout
        val deadline = TimeSource.Monotonic.markNow() + timeout
        var latest = transfer.baseline
        var wasCleared = false
        var polled = false
        while (true) {
            val finishing = lock.withLock {
                if (session.state != SessionState.RUNNING) return
                session.finishRequested
            }
            val (read, open) = try {
                // In this order: session cookies are gone as soon as the last window closes.
                transfer.read().let { it to windowOpen() }
            } catch (e: IOException) {
                // Quitting the whole browser closes the window too: a login seen there before still counts.
                if (transfer.browserIsAlive || !polled || (session.clearance != null && !wasCleared)) throw e
                val state = if (session.clearance == null) SessionState.DONE else SessionState.SOLVED
                end(session, state) { transfer.store(latest) }
                return
            }
            polled = true
            latest = if (open) read else (read + latest).distinctBy { it.key() }
            val cleared = session.clearance != null && latest.any { it.name == session.clearance }
            val expired = deadline.hasPassedNow()
            val store = { transfer.store(latest) }
            when {
                // One more round after the first sight, for the cookies set by the page's reload.
                cleared && (wasCleared || finishing || !open || expired) -> end(session, SessionState.SOLVED, store = store)
                finishing -> end(session, SessionState.DONE, store = store)
                !open && session.clearance != null -> end(session, SessionState.CANCELLED)
                !open -> end(session, SessionState.DONE, store = store)
                expired && session.purpose == SessionPurpose.SITE -> end(session, SessionState.TIMED_OUT, store = store)
                expired -> end(session, SessionState.TIMED_OUT)
            }
            wasCleared = cleared
            lock.withLock {
                var left = pollInterval.inWholeNanoseconds
                while (session.state == SessionState.RUNNING && !session.finishRequested && left > 0) {
                    left = changed.awaitNanos(left)
                }
            }
        }
    }

    /** Hands the site's cookies to the window's profile, and what changed there back to the store. */
    private inner class Transfer(private val session: Session, private val browser: BrowserProcess) {
        private val sent: List<StoredCookie>

        val browserIsAlive get() = browser.isAlive

        /** The site's cookies in the profile before the window opens. */
        val baseline: List<StoredCookie>

        init {
            val challenge = session.purpose == SessionPurpose.CHALLENGE
            if (challenge) {
                write(
                    readAll().filter { raw ->
                        cdpToStored(raw)?.let { it.name in CLEARANCE_COOKIES && it.belongsTo(session.site) } == true
                    }.map(::cdpDeletion),
                )
            }
            sent = cookies.snapshot().filter {
                it.belongsTo(session.site) &&
                    // Worthless in a browser with another User-Agent.
                    (it.name !in CLEARANCE_COOKIES || (!challenge && it.userAgent == browser.userAgent))
            }
            write(sent.map { it.toCdp() })
            baseline = read()
        }

        fun read(): List<StoredCookie> = siteCookies(readAll(), session.site)

        fun store(latest: List<StoredCookie>) {
            val sentKeys = sent.mapTo(HashSet()) { it.key() }
            val untouched = baseline.filterTo(HashSet()) { it.key() in sentKeys }
            // Only what the browser had accepted can have been removed there.
            val removedKeys = untouched.map { it.key() } - latest.mapTo(HashSet()) { it.key() }
            if (session.purpose == SessionPurpose.CHALLENGE) cookies.removeClearance(session.url)
            cookies.merge(
                changed = latest.filter { it !in untouched }.map {
                    if (it.name in CLEARANCE_COOKIES) it.copy(userAgent = browser.userAgent) else it
                },
                removed = sent.filter { it.key() in removedKeys },
            )
        }

        private fun readAll(): List<JsonObject> =
            browser.cdp.call("Storage.getCookies").getValue("cookies").jsonArray.map { it.jsonObject }

        /** One command per cookie, because the browser refuses a whole list for one bad entry. */
        private fun write(params: List<JsonObject>) {
            val replies = params.map {
                browser.cdp.send("Storage.setCookies", buildJsonObject { put("cookies", JsonArray(listOf(it))) })
            }
            try {
                CompletableFuture.allOf(*replies.toTypedArray()).get(WRITE_TIMEOUT.inWholeSeconds, TimeUnit.SECONDS)
            } catch (_: ExecutionException) {
                // A refused cookie. A lost connection shows in the next call.
            }
        }
    }

    private companion object {
        val CLOSE_WAIT = 5.seconds
        val WRITE_TIMEOUT = 10.seconds

        fun StoredCookie.key() = listOf(name, domain.lowercase(), path, hostOnly)

        fun pages(cdp: CdpConnection): Set<String> =
            cdp.call("Target.getTargets").getValue("targetInfos").jsonArray
                .map { it.jsonObject }
                .filter { it.getValue("type").jsonPrimitive.content == "page" }
                .mapTo(HashSet()) { it.getValue("targetId").jsonPrimitive.content }
    }
}
