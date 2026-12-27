package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.Closeable
import java.io.File
import java.io.IOException
import java.net.InetAddress
import java.net.Proxy
import java.net.ServerSocket
import java.nio.file.Files
import java.nio.file.attribute.PosixFilePermissions
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

enum class BrowserMode { HEADLESS, WINDOW }

/** One running browser and the connection to it. Get one from [BrowserHost.acquire]. */
class BrowserProcess private constructor(
    internal val process: Process,
    val cdp: CdpConnection,
    val debugPort: Int,
    val userAgent: String,
    internal val product: String,
    private val pidFile: File,
) : Closeable {
    private val closed = AtomicBoolean()

    val isAlive: Boolean
        get() = !closed.get() && process.isAlive && cdp.isOpen

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        // Listed before asking it to quit: children of an exited process can't be found any more.
        val handles = tree(process.toHandle())
        if (cdp.isOpen) {
            cdp.send("Browser.close")
            awaitExit(listOf(process.toHandle()), STOP_GRACE)
        }
        cdp.close()
        // Ends the watchdog's stdin, so it kills a browser that is still there.
        runCatching { process.outputStream.close() }
        val allHandles = (handles + tree(process.toHandle())).distinctBy { it.pid() }
        terminate(allHandles)
        pidFile.delete()
    }

    internal companion object {
        private val STOP_GRACE = 3.seconds
        private val START_TIMEOUT = 15.seconds
        private val POLL = 50.milliseconds

        /** Kills the browser when the sidecar's end of stdin closes, also when the sidecar was killed. */
        private const val WATCHDOG =
            "exec 3<&0; \"$@\" </dev/null & p=$!; (read -r _ <&3; kill \$p) & w=$!; exec 3<&-; wait \$p; rc=\$?; kill \$w 2>/dev/null; exit \$rc"

        private val statusClient = OkHttpClient.Builder()
            .proxy(Proxy.NO_PROXY)
            .connectTimeout(1, TimeUnit.SECONDS)
            .readTimeout(1, TimeUnit.SECONDS)
            .build()

        fun start(
            browser: InstalledBrowser,
            mode: BrowserMode,
            profileDir: File,
            pidFile: File,
            extraArgs: List<String>,
            userAgent: String?,
        ): BrowserProcess {
            killStale(pidFile)
            val port = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
            val command = buildList {
                if (!System.getProperty("os.name").startsWith("Windows")) {
                    addAll(listOf("/bin/sh", "-c", WATCHDOG, "kk"))
                }
                add(browser.executable.absolutePath)
                add("--user-data-dir=${profileDir.absolutePath}")
                add("--remote-debugging-port=$port")
                add("--no-first-run")
                add("--no-default-browser-check")
                add("--no-startup-window")
                if (mode == BrowserMode.HEADLESS) {
                    add("--headless=new")
                    add("--mute-audio")
                    if (userAgent != null) add("--user-agent=$userAgent")
                }
                addAll(extraArgs)
            }
            val builder = ProcessBuilder(command)
                .redirectOutput(ProcessBuilder.Redirect.DISCARD)
                .redirectError(ProcessBuilder.Redirect.DISCARD)
            // The AppImage's libraries must not leak into the system's browser.
            if ("APPDIR" in builder.environment()) builder.environment().remove("LD_LIBRARY_PATH")

            val process = builder.start()
            var connection: CdpConnection? = null
            try {
                writePid(pidFile, process.toHandle())
                val cdp = CdpConnection.connect(awaitDebugger(port, process))
                connection = cdp
                cdp.call("Browser.setDownloadBehavior", buildJsonObject { put("behavior", "deny") })
                val version = cdp.call("Browser.getVersion")
                return BrowserProcess(
                    process = process,
                    cdp = cdp,
                    debugPort = port,
                    userAgent = version.getValue("userAgent").jsonPrimitive.content,
                    product = version.getValue("product").jsonPrimitive.content,
                    pidFile = pidFile,
                )
            } catch (e: Throwable) {
                connection?.close()
                terminate(tree(process.toHandle()))
                pidFile.delete()
                if (e !is IOException) throw e
                throw IOException("${browser.name} did not start: ${e.message}", e)
            }
        }

        /** Waits for the debugging endpoint and returns the browser's WebSocket URL. */
        private fun awaitDebugger(port: Int, process: Process): String {
            val request = Request.Builder().url("http://127.0.0.1:$port/json/version").build()
            val deadline = System.nanoTime() + START_TIMEOUT.inWholeNanoseconds
            while (System.nanoTime() < deadline) {
                if (!process.isAlive) throw IOException("it exited with code ${process.exitValue()}")
                val url = runCatching {
                    statusClient.newCall(request).execute().use { response ->
                        Json.parseToJsonElement(response.body.string())
                            .jsonObject["webSocketDebuggerUrl"]?.jsonPrimitive?.content
                    }
                }.getOrNull()
                if (url != null) return url
                Thread.sleep(POLL.inWholeMilliseconds)
            }
            throw IOException("no answer within $START_TIMEOUT")
        }

        private fun writePid(pidFile: File, handle: ProcessHandle) {
            val started = handle.info().startInstant().orElse(null) ?: return
            pidFile.writeText("${handle.pid()} ${started.toEpochMilli()}")
        }

        /** Ends a browser an earlier run left behind. A reused pid has another start time and is left alone. */
        private fun killStale(pidFile: File) {
            if (!pidFile.isFile) return
            val fields = pidFile.readText().trim().split(' ')
            val pid = fields.getOrNull(0)?.toLongOrNull()
            val started = fields.getOrNull(1)?.toLongOrNull()
            if (pid != null && started != null) {
                val handle = ProcessHandle.of(pid).orElse(null)
                if (handle != null && handle.info().startInstant().orElse(null)?.toEpochMilli() == started) {
                    terminate(tree(handle))
                }
            }
            pidFile.delete()
        }

        private fun tree(root: ProcessHandle): List<ProcessHandle> =
            listOf(root) + root.descendants().use { it.toList() }

        private fun terminate(handles: List<ProcessHandle>) {
            // Children of a browser that just quit usually follow within a moment.
            if (handles.firstOrNull()?.isAlive == false) awaitExit(handles, 500.milliseconds)
            handles.filter { it.isAlive }.forEach { it.destroy() }
            awaitExit(handles, STOP_GRACE)
            handles.filter { it.isAlive }.forEach { it.destroyForcibly() }
            awaitExit(handles, 1.seconds)
        }

        /** An interrupted thread stops waiting and keeps its flag, so the caller goes on to kill. */
        private fun awaitExit(handles: List<ProcessHandle>, timeout: Duration) {
            val deadline = System.nanoTime() + timeout.inWholeNanoseconds
            try {
                while (handles.any { it.isAlive } && System.nanoTime() < deadline) Thread.sleep(20)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
    }
}

/**
 * Starts browsers on demand, at most one per [BrowserMode], and stops one that had no lease for [idleTimeout].
 */
class BrowserHost(
    private val homeDir: File,
    val locator: BrowserLocator = BrowserLocator(homeDir),
    private val extraArgs: List<String> = emptyList(),
    private val idleTimeout: Duration = 60.seconds,
) : Closeable {
    class Lease internal constructor(
        val browser: BrowserProcess,
        private val release: () -> Unit,
    ) : Closeable {
        private val closed = AtomicBoolean()

        override fun close() {
            if (closed.compareAndSet(false, true)) release()
        }
    }

    /** Guarded by its own monitor, so that starting one mode does not hold up the other. */
    private class Slot {
        var browser: BrowserProcess? = null
        var idleStop: ScheduledFuture<*>? = null

        /** Changes on every acquire and release: an idle stop that is already running then does nothing. */
        var generation = 0

        @Volatile
        var leases = 0
    }

    private val slots = BrowserMode.entries.associateWith { Slot() }
    private val timer = ScheduledThreadPoolExecutor(1) { task ->
        Thread(task, "browser-idle").apply { isDaemon = true }
    }.apply { removeOnCancelPolicy = true }

    @Volatile
    private var closed = false

    fun acquire(mode: BrowserMode): Lease {
        val slot = slots.getValue(mode)
        synchronized(slot) {
            check(!closed) { "The browser host is closed" }
            slot.generation++
            slot.idleStop?.cancel(false)
            slot.idleStop = null
            val browser = slot.browser?.takeIf { it.isAlive } ?: run {
                slot.browser?.close()
                slot.browser = null
                start(mode).also { slot.browser = it }
            }
            slot.leases++
            return Lease(browser) { release(slot) }
        }
    }

    fun openLeases(mode: BrowserMode): Int = slots.getValue(mode).leases

    override fun close() {
        closed = true
        for (slot in slots.values) {
            synchronized(slot) {
                slot.idleStop?.cancel(false)
                slot.browser?.close()
                slot.browser = null
            }
        }
        timer.shutdownNow()
    }

    private fun release(slot: Slot) {
        synchronized(slot) {
            slot.leases--
            val generation = ++slot.generation
            if (slot.leases > 0 || closed) return
            slot.idleStop = timer.schedule(
                {
                    synchronized(slot) {
                        if (slot.generation == generation) {
                            slot.browser?.close()
                            slot.browser = null
                        }
                    }
                },
                idleTimeout.inWholeMilliseconds,
                TimeUnit.MILLISECONDS,
            )
        }
    }

    private fun start(mode: BrowserMode): BrowserProcess {
        val found = locator.find()
        val dir = File(homeDir, "browser").also(::ownerOnly)
        val folder = mode.name.lowercase()
        val profile = if (isSnap(found.executable)) {
            // A snap can't read hidden folders.
            File(System.getProperty("user.home"), "snap/${snapName(found.executable)}/common/komakit/$folder")
        } else {
            File(dir, folder)
        }
        ownerOnly(profile)
        val pidFile = File(dir, "$folder.pid")
        fun launch(userAgent: String?) = retrying {
            BrowserProcess.start(found, mode, profile, pidFile, extraArgs, userAgent)
        }
        if (mode == BrowserMode.WINDOW) return launch(null)

        // The headless UA says "HeadlessChrome" and can only be replaced at the start.
        val cache = File(dir, "headless-ua.txt")
        val cached = if (cache.isFile) cache.readLines().takeIf { it.size == 2 } else null
        var browser = launch(cached?.get(1))
        if (cached != null && cached[0] != browser.product) {
            browser.close()
            cache.delete()
            browser = launch(null)
        }
        if (HEADLESS_MARK in browser.userAgent) {
            val cleaned = browser.userAgent.replace(HEADLESS_MARK, "Chrome")
            cache.writeText("${browser.product}\n$cleaned")
            browser.close()
            browser = launch(cleaned)
        }
        return browser
    }

    /** The port is picked before the browser binds it, so a start can lose it to another program. */
    private fun <T> retrying(block: () -> T): T {
        var attempt = 1
        while (true) {
            try {
                return block()
            } catch (e: IOException) {
                if (attempt++ == START_ATTEMPTS) throw e
            }
        }
    }

    private fun ownerOnly(dir: File) {
        Files.createDirectories(dir.toPath())
        if ("posix" in dir.toPath().fileSystem.supportedFileAttributeViews()) {
            Files.setPosixFilePermissions(dir.toPath(), PosixFilePermissions.fromString("rwx------"))
        }
    }

    /** `/snap/bin/name[.app]` or `/snap/name/…`. */
    private fun snapName(executable: File): String {
        val parts = executable.path.removePrefix("/snap/").split('/')
        return if (parts.first() == "bin") executable.name.substringBefore('.') else parts.first()
    }

    private companion object {
        const val HEADLESS_MARK = "HeadlessChrome"
        const val START_ATTEMPTS = 3
    }
}
