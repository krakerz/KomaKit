package rie_zel.komakit.desktop

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

@Serializable
data class SavedManga(
    val sourcePackage: String,
    val sourceId: Long,
    val sourceName: String,
    val url: String,
    val title: String,
    val thumbnailUrl: String? = null,
    val author: String? = null,
    val artist: String? = null,
    val description: String? = null,
    val genre: String? = null,
    val status: Int = 0,
    val addedAt: Long = System.currentTimeMillis(),
) {
    val key: String get() = "$sourcePackage|$sourceId|$url"
}

@Serializable
data class ReadingProgress(
    val mangaKey: String,
    val chapterUrl: String,
    val chapterName: String,
    val pageIndex: Int,
    val pageCount: Int,
    val completed: Boolean = false,
    val updatedAt: Long = System.currentTimeMillis(),
)

@Serializable
data class DesktopLibrarySnapshot(
    val manga: List<SavedManga> = emptyList(),
    val progress: Map<String, ReadingProgress> = emptyMap(),
)

@Serializable
data class DesktopPreferences(
    val darkTheme: Boolean = true,
    val readerMode: String = "WEBTOON",
)

/**
 * Lightweight atomic JSON store for desktop library entries, reading progress, and UI settings.
 */
class DesktopLibraryStore(private val baseDir: File) {
    private val json = Json {
        prettyPrint = true
        ignoreUnknownKeys = true
        encodeDefaults = true
    }
    private val libraryFile = File(baseDir, "library.json")
    private val prefsFile = File(baseDir, "ui-prefs.json")

    init {
        baseDir.mkdirs()
    }

    @Synchronized
    fun loadLibrary(): DesktopLibrarySnapshot {
        if (!libraryFile.isFile) return DesktopLibrarySnapshot()
        return runCatching { json.decodeFromString<DesktopLibrarySnapshot>(libraryFile.readText()) }
            .getOrElse { DesktopLibrarySnapshot() }
    }

    @Synchronized
    fun saveLibrary(snapshot: DesktopLibrarySnapshot) {
        atomicWrite(libraryFile, json.encodeToString(snapshot))
    }

    @Synchronized
    fun addOrUpdateManga(entry: SavedManga): DesktopLibrarySnapshot {
        val cur = loadLibrary()
        val updated = cur.manga.filterNot { it.key == entry.key } + entry
        return cur.copy(manga = updated.sortedByDescending { it.addedAt }).also(::saveLibrary)
    }

    @Synchronized
    fun removeManga(key: String): DesktopLibrarySnapshot {
        val cur = loadLibrary()
        return cur.copy(
            manga = cur.manga.filterNot { it.key == key },
            progress = cur.progress.filterKeys { !it.startsWith("$key::") },
        ).also(::saveLibrary)
    }

    @Synchronized
    fun saveProgress(entry: ReadingProgress): DesktopLibrarySnapshot {
        val cur = loadLibrary()
        val progressKey = "${entry.mangaKey}::${entry.chapterUrl}"
        return cur.copy(progress = cur.progress + (progressKey to entry)).also(::saveLibrary)
    }

    @Synchronized
    fun loadPreferences(): DesktopPreferences {
        if (!prefsFile.isFile) return DesktopPreferences()
        return runCatching { json.decodeFromString<DesktopPreferences>(prefsFile.readText()) }
            .getOrElse { DesktopPreferences() }
    }

    @Synchronized
    fun savePreferences(prefs: DesktopPreferences) {
        atomicWrite(prefsFile, json.encodeToString(prefs))
    }

    private fun atomicWrite(target: File, content: String) {
        val tmp = File(target.parentFile, "${target.name}.tmp")
        tmp.writeText(content)
        Files.move(tmp.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
    }
}
