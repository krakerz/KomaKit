package rie_zel.komakit.desktop.browser

import java.io.File
import java.io.IOException
import java.util.Properties

data class InstalledBrowser(val name: String, val executable: File)

class BrowserNotFoundException(message: String) : IOException(message)

/** Finds an installed Chromium-family browser, or the one set in `homeDir/browser.properties`. */
class BrowserLocator(
    private val homeDir: File,
    private val env: (String) -> String? = System::getenv,
    private val osName: String = System.getProperty("os.name"),
    private val isExecutable: (File) -> Boolean = File::canExecute,
) {
    private val settingsFile = File(homeDir, "browser.properties")

    fun configuredPath(): String? {
        if (!settingsFile.isFile) return null
        val props = Properties()
        settingsFile.reader().use { props.load(it) }
        return props.getProperty("path")?.takeIf { it.isNotEmpty() }
    }

    /** Persists [path] as the browser to use, or goes back to automatic for null. */
    fun setConfiguredPath(path: String?) {
        if (path == null) {
            settingsFile.delete()
            return
        }
        val file = File(path)
        require(file.isAbsolute && usable(file)) { "Not an executable file: $path" }
        val props = Properties().apply { setProperty("path", file.absolutePath) }
        homeDir.mkdirs()
        settingsFile.writer().use { props.store(it, "KomaKit Desktop browser") }
    }

    /** A configured browser that is gone is an error: there is no silent fallback. */
    fun find(): InstalledBrowser {
        val configured = configuredPath()
        if (configured != null) {
            val file = File(configured)
            if (!usable(file)) {
                throw BrowserNotFoundException("The browser set in Settings is missing or not executable: $configured")
            }
            return InstalledBrowser(file.nameWithoutExtension, file)
        }
        return installed().firstOrNull() ?: throw BrowserNotFoundException(
            "No supported browser found. Install Chromium, Chrome, Edge, Brave, Vivaldi or Opera, " +
                "or set its path in Settings.",
        )
    }

    private fun usable(file: File): Boolean = !file.isDirectory && isExecutable(file)

    private fun installed(): Sequence<InstalledBrowser> = when {
        osName.startsWith("Windows") -> windows()
        osName.startsWith("Mac") -> mac()
        else -> linux()
    }.filter { usable(it.executable) }

    private fun linux(): Sequence<InstalledBrowser> {
        val dirs = env("PATH").orEmpty().split(':').filter { it.startsWith("/") }
        val hits = LINUX_NAMES.mapNotNull { name ->
            dirs.map { File(it, name) }.firstOrNull(::usable)?.let { InstalledBrowser(name, it) }
        }
        // A snap cannot read hidden folders, so prefer any other browser.
        val (snaps, others) = hits.partition { isSnap(it.executable) }
        return (others + snaps).asSequence()
    }

    private fun windows(): Sequence<InstalledBrowser> {
        val bases = listOf("ProgramFiles", "ProgramFiles(x86)", "LocalAppData").mapNotNull(env)
        return WINDOWS_BROWSERS.asSequence().flatMap { (name, relative) ->
            bases.asSequence().map { InstalledBrowser(name, File(it, relative)) }
        }
    }

    private fun mac(): Sequence<InstalledBrowser> = MAC_BROWSERS.asSequence().map { name ->
        InstalledBrowser(name, File("/Applications/$name.app/Contents/MacOS/$name"))
    }

    private companion object {
        val LINUX_NAMES = listOf(
            "chromium",
            "chromium-browser",
            "google-chrome-stable",
            "google-chrome",
            "brave",
            "brave-browser",
            "microsoft-edge-stable",
            "vivaldi-stable",
            "vivaldi",
            "opera",
        )
        val WINDOWS_BROWSERS = listOf(
            "Google Chrome" to "Google/Chrome/Application/chrome.exe",
            "Chromium" to "Chromium/Application/chrome.exe",
            "Brave" to "BraveSoftware/Brave-Browser/Application/brave.exe",
            "Vivaldi" to "Vivaldi/Application/vivaldi.exe",
            "Microsoft Edge" to "Microsoft/Edge/Application/msedge.exe",
        )
        val MAC_BROWSERS = listOf("Google Chrome", "Chromium", "Brave Browser", "Vivaldi", "Microsoft Edge")
    }
}

/** `/snap/bin/x` links to `/usr/bin/snap`, so the path itself is checked as well as its target. */
internal fun isSnap(executable: File): Boolean =
    executable.invariantSeparatorsPath.startsWith("/snap/") || runCatching { executable.canonicalPath }.getOrNull()?.startsWith("/snap/") == true
