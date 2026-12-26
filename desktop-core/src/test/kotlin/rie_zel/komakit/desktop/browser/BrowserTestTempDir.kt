package rie_zel.komakit.desktop.browser

import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.TimeUnit

internal fun createBrowserTestTempDir(prefix: String): File =
    Files.createTempDirectory(prefix).toFile()

/** Retries cleanup so transient Windows locks from exiting browser children do not fail teardown. */
internal fun deleteBrowserTestTempDir(dir: File, timeoutSeconds: Long = 10) {
    val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(timeoutSeconds)
    while (dir.exists()) {
        if (dir.deleteRecursively()) return
        if (System.nanoTime() >= deadline) {
            val remaining = dir.walkBottomUp()
                .filter { it != dir }
                .take(10)
                .map { it.relativeTo(dir).path }
                .toList()
            throw IOException("Timed out deleting $dir after ${timeoutSeconds}s; remaining: $remaining")
        }
        Thread.sleep(100)
    }
}
