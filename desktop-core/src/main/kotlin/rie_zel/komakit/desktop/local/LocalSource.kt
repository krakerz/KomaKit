package rie_zel.komakit.desktop.local

import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.w3c.dom.Element
import rie_zel.komakit.desktop.DesktopRuntime
import rie_zel.komakit.desktop.apk.ApkParser
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.Properties
import java.util.zip.ZipEntry
import java.util.zip.ZipException
import java.util.zip.ZipFile
import javax.xml.parsers.DocumentBuilderFactory

/**
 * The built-in source over a folder laid out like the Android app's local source:
 * `<folder>/<Title>/<Chapter>/` with images, or `<Chapter>.cbz` / `.zip`.
 *
 * A manga url is its folder name, a chapter url `<title>/<chapter>`, or the title alone when the images sit
 * directly in the title folder.
 */
class LocalSource(
    private val homeDir: File,
    private val maxEntryBytes: Long = DesktopRuntime.MAX_IMAGE_BYTES,
    private val maxArchiveBytes: Long = MAX_ARCHIVE_BYTES,
) : CatalogueSource {

    override val id: Long = ID
    override val name: String = NAME
    override val lang: String = "other"
    override val supportsLatest: Boolean = true

    private val settingsFile = File(homeDir, "local-source.properties")
    private val cacheDir = File(homeDir, "local-cache")

    private val configuredPath: String?
        get() {
            if (!settingsFile.isFile) return null
            val props = Properties()
            settingsFile.reader().use { props.load(it) }
            return props.getProperty("dir")?.takeIf { it.isNotEmpty() }
        }

    /** The folder in use and whether it is the default one, which is created on first use. */
    fun folder(): Pair<File, Boolean> {
        val configured = configuredPath
        return if (configured != null) {
            File(configured) to false
        } else {
            File(homeDir, "local").apply { mkdirs() }.absoluteFile to true
        }
    }

    /** Persists [path] as the folder, or goes back to the default for null. */
    fun setFolder(path: String?) {
        if (path == null) {
            settingsFile.delete()
            return
        }
        val dir = File(path)
        require(dir.isAbsolute && dir.isDirectory && dir.canRead()) { "Not a readable folder: $path" }
        val props = Properties().apply { setProperty("dir", dir.absolutePath) }
        homeDir.mkdirs()
        settingsFile.writer().use { props.store(it, "KomaKit Desktop local source") }
    }

    private fun root(): File {
        val dir = folder().first
        check(dir.isDirectory && dir.canRead()) { "Local folder is not readable: ${dir.path}" }
        return dir
    }

    /** The file behind a `file://` image url, refused unless it is inside the local folder or the cache. */
    fun resolveImage(url: String): File {
        require(url.startsWith(FILE_PREFIX)) { "Refusing file url: $url" }
        val file = File(url.removePrefix(FILE_PREFIX))
        val bases = listOfNotNull(folder().first, cacheDir)
        require(file.isAbsolute && file.isFile && bases.any { file.isInside(it) }) {
            "Refusing to read outside the local folder: $url"
        }
        return file
    }

    private fun resolveEntry(url: String, maxDepth: Int): File {
        val root = root()
        val parts = url.split('/')
        require(
            !File(url).isAbsolute &&
                parts.size <= maxDepth &&
                parts.none { it.isEmpty() || it.startsWith('.') || it.contains('\\') || it.contains(':') || it.contains('\u0000') },
        ) {
            "Invalid local url: $url"
        }
        val file = parts.fold(root) { dir, part -> File(dir, part) }
        require(file.isInside(root)) { "Invalid local url: $url" }
        require(file.exists()) { "Not found in the local folder: $url" }
        return file
    }

    // Canonical paths, so a symlink can't lead out of the folder.
    private fun File.isInside(base: File): Boolean = try {
        canonicalPath.startsWith(base.canonicalPath.removeSuffix(File.separator) + File.separator)
    } catch (_: IOException) {
        false
    }

    private fun visibleChildren(dir: File, base: File): List<File> =
        dir.listFiles { f -> !f.name.startsWith('.') && f.isInside(base) }.orEmpty().toList()

    private fun images(dir: File, base: File): List<File> = visibleChildren(dir, base)
        .filter { it.isFile && isImage(it.name) }
        .sortedWith(compareBy(NATURAL_ORDER) { it.name })

    private fun looseImages(titleDir: File, root: File): List<File> = images(titleDir, root).filterNot { isCover(it) }

    private fun isCover(file: File) = file.nameWithoutExtension.equals("cover", ignoreCase = true)

    private fun isArchive(file: File) = file.isFile && file.extension.lowercase() in ARCHIVE_EXTENSIONS

    /** Chapters in reading order. */
    private fun chapterFiles(titleDir: File, root: File): List<File> {
        val chapters = visibleChildren(titleDir, root)
            .filter { isArchive(it) || (it.isDirectory && images(it, root).isNotEmpty()) }
            .sortedWith(compareBy(NATURAL_ORDER) { chapterName(it) })
        return chapters.ifEmpty { if (looseImages(titleDir, root).isEmpty()) emptyList() else listOf(titleDir) }
    }

    private fun chapterName(file: File): String = if (file.isDirectory) file.name else file.nameWithoutExtension

    private fun titles(root: File): List<File> = visibleChildren(root, root)
        .filter { it.isDirectory && chapterFiles(it, root).isNotEmpty() }

    private fun mangaPage(page: Int, dirs: List<File>, root: File): MangasPage {
        val from = (page.coerceAtLeast(1) - 1L) * PAGE_SIZE
        val mangas = dirs.drop(from.coerceAtMost(dirs.size.toLong()).toInt()).take(PAGE_SIZE).map { dir ->
            SManga.create().apply {
                url = dir.name
                title = dir.name
                thumbnail_url = coverOf(dir, root)
            }
        }
        return MangasPage(mangas, from + PAGE_SIZE < dirs.size)
    }

    override suspend fun getPopularManga(page: Int): MangasPage = getSearchManga(page, "", FilterList())

    override suspend fun getLatestUpdates(page: Int): MangasPage {
        val root = root()
        return mangaPage(page, titles(root).sortedByDescending { it.lastModified() }, root)
    }

    override suspend fun getSearchManga(page: Int, query: String, filters: FilterList): MangasPage {
        val root = root()
        val dirs = titles(root)
            .filter { it.name.contains(query, ignoreCase = true) }
            .sortedWith(compareBy(NATURAL_ORDER) { it.name })
        return mangaPage(page, dirs, root)
    }

    override suspend fun getMangaUpdate(
        manga: SManga,
        chapters: List<SChapter>,
        fetchDetails: Boolean,
        fetchChapters: Boolean,
    ): SMangaUpdate {
        val dir = resolveEntry(manga.url, maxDepth = 1)
        require(dir.isDirectory) { "Not a title folder: ${manga.url}" }
        val root = root()
        if (fetchDetails) {
            manga.title = dir.name
            manga.thumbnail_url = coverOf(dir, root)
            readDetails(dir, root)?.applyTo(manga)
        }
        return SMangaUpdate(manga, if (fetchChapters) chapterList(dir, root) else chapters)
    }

    private fun chapterList(titleDir: File, root: File): List<SChapter> =
        chapterFiles(titleDir, root).asReversed().map { file ->
            SChapter.create().apply {
                url = if (file == titleDir) titleDir.name else "${titleDir.name}/${file.name}"
                name = chapterName(file)
                date_upload = file.lastModified()
                chapter_number = chapterNumber(name)
            }
        }

    override suspend fun getPageList(chapter: SChapter): List<Page> {
        val file = resolveEntry(chapter.url, maxDepth = 2)
        val root = root()
        val pages = when {
            '/' !in chapter.url -> looseImages(file, root)
            file.isDirectory -> images(file, root)
            isArchive(file) -> extract(file)
            else -> emptyList()
        }
        check(pages.isNotEmpty()) { "No images in ${chapter.url}" }
        return pages.mapIndexed { index, image ->
            val url = FILE_PREFIX + image.absolutePath
            Page(index, url, url)
        }
    }

    private fun cacheKey(archive: File): String = ApkParser.sha256Hex(
        "${archive.absolutePath}\n${archive.length()}\n${archive.lastModified()}".toByteArray(),
    )

    // Older archivers store names in a local code page, which the default UTF-8 rejects.
    private fun <T> openZip(file: File, block: (ZipFile) -> T): T {
        val zip = try {
            ZipFile(file)
        } catch (_: ZipException) {
            ZipFile(file, Charsets.ISO_8859_1)
        }
        return zip.use(block)
    }

    private fun imageEntries(zip: ZipFile): List<ZipEntry> = zip.entries().asSequence()
        .filter { entry ->
            !entry.isDirectory &&
                isImage(entry.name) &&
                entry.name.split('/').none { it.startsWith('.') || it == "__MACOSX" }
        }
        .sortedWith(compareBy(NATURAL_ORDER) { it.name })
        .toList()

    private fun extensionOf(name: String) = name.substringAfterLast('.', "").lowercase()

    private fun isImage(name: String) = extensionOf(name) in IMAGE_EXTENSIONS

    /** Copies at most [limit] bytes, counted as they are read since the declared size can lie. */
    private fun InputStream.copyCapped(out: OutputStream, limit: Long): Long {
        val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
        var total = 0L
        while (true) {
            val read = read(buffer)
            if (read < 0) return total
            total += read
            check(total <= limit) { "Archive exceeds the size limit" }
            out.write(buffer, 0, read)
        }
    }

    private fun extract(archive: File): List<File> {
        val target = File(cacheDir, cacheKey(archive))
        if (!target.isDirectory) {
            cacheDir.mkdirs()
            val staging = Files.createTempDirectory(cacheDir.toPath(), ".tmp-").toFile()
            try {
                openZip(archive) { zip ->
                    val entries = imageEntries(zip)
                    check(entries.isNotEmpty()) { "No images in ${archive.name}" }
                    check(entries.size <= MAX_ARCHIVE_ENTRIES) { "Too many images in ${archive.name}" }
                    var remaining = maxArchiveBytes
                    entries.forEachIndexed { index, entry ->
                        // Generated names: nothing from the archive becomes part of a path.
                        val out = File(staging, "%04d.%s".format(index, extensionOf(entry.name)))
                        zip.getInputStream(entry).use { input ->
                            out.outputStream().use { remaining -= input.copyCapped(it, minOf(maxEntryBytes, remaining)) }
                        }
                    }
                }
                Files.move(staging.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE)
            } finally {
                staging.deleteRecursively()
            }
        }
        target.setLastModified(System.currentTimeMillis())
        pruneCache(keep = target)
        return images(target, cacheDir)
    }

    private fun pruneCache(keep: File) {
        cacheDir.listFiles { f -> f.isDirectory && f != keep && CACHE_KEY.matches(f.name) }
            .orEmpty()
            .sortedByDescending { it.lastModified() }
            .drop(CACHED_ARCHIVES - 1)
            .forEach { it.deleteRecursively() }
    }

    private fun coverOf(titleDir: File, root: File): String? {
        val cover = runCatching {
            images(titleDir, root).firstOrNull { isCover(it) }
                ?: chapterFiles(titleDir, root).firstOrNull()?.let { first ->
                    when {
                        first == titleDir -> looseImages(titleDir, root).firstOrNull()
                        first.isDirectory -> images(first, root).firstOrNull()
                        else -> archiveCover(first)
                    }
                }
        }.onFailure { System.err.println("local: no cover for ${titleDir.name}: $it") }.getOrNull()
        return cover?.let { FILE_PREFIX + it.absolutePath }
    }

    private fun archiveCover(archive: File): File? {
        val coverDir = File(cacheDir, "covers")
        val key = cacheKey(archive)
        coverDir.listFiles { f -> f.nameWithoutExtension == key }?.firstOrNull()?.let { return it }
        return openZip(archive) { zip ->
            val entry = imageEntries(zip).firstOrNull() ?: return@openZip null
            coverDir.mkdirs()
            val staged = File(coverDir, "$key.part")
            try {
                zip.getInputStream(entry).use { input ->
                    staged.outputStream().use { input.copyCapped(it, maxEntryBytes) }
                }
                File(coverDir, "$key.${extensionOf(entry.name)}").takeIf { staged.renameTo(it) }
            } finally {
                staged.delete()
            }
        }
    }

    private data class Details(
        val author: String?,
        val artist: String?,
        val description: String?,
        val genre: String?,
        val status: Int?,
    ) {
        fun applyTo(manga: SManga) {
            author?.let { manga.author = it }
            artist?.let { manga.artist = it }
            description?.let { manga.description = it }
            genre?.let { manga.genre = it }
            status?.let { manga.status = it }
        }
    }

    /** The first readable of: the title's ComicInfo.xml, its details.json, the first chapter's ComicInfo.xml. */
    private fun readDetails(titleDir: File, root: File): Details? {
        fun visibleFile(dir: File, name: String) =
            visibleChildren(dir, root).firstOrNull { it.isFile && it.name == name }

        fun <T> attempt(what: String, block: () -> T?): T? = runCatching(block)
            .onFailure { System.err.println("local: cannot read $what of ${titleDir.name}: $it") }
            .getOrNull()

        return attempt(COMIC_INFO) { visibleFile(titleDir, COMIC_INFO)?.inputStream()?.use(::parseComicInfo) }
            ?: attempt(DETAILS_JSON) { visibleFile(titleDir, DETAILS_JSON)?.inputStream()?.use(::parseDetailsJson) }
            ?: attempt("chapter $COMIC_INFO") {
                val first = chapterFiles(titleDir, root).firstOrNull()
                when {
                    first == null -> null
                    first.isDirectory -> visibleFile(first, COMIC_INFO)?.inputStream()?.use(::parseComicInfo)
                    else -> openZip(first) { zip ->
                        zip.getEntry(COMIC_INFO)?.let { entry -> zip.getInputStream(entry).use(::parseComicInfo) }
                    }
                }
            }
    }

    private fun parseComicInfo(input: InputStream): Details {
        val factory = DocumentBuilderFactory.newInstance().apply {
            // No DTDs, so no external or exploding entities.
            setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
        }
        val bytes = input.readNBytes(MAX_METADATA_BYTES)
        val elements = factory.newDocumentBuilder().parse(bytes.inputStream()).documentElement.childNodes
        val fields = (0 until elements.length)
            .mapNotNull { elements.item(it) as? Element }
            .associate { it.tagName to it.textContent.trim() }
            .filterValues { it.isNotEmpty() }

        return Details(
            author = fields["Writer"],
            artist = fields["Penciller"],
            description = fields["Summary"],
            genre = listOfNotNull(fields["Genre"], fields["Tags"]).joinToString().takeIf { it.isNotEmpty() },
            status = fields["PublishingStatusTachiyomi"]?.let { COMIC_INFO_STATUS[it.lowercase()] },
        )
    }

    private fun parseDetailsJson(input: InputStream): Details {
        val json = Json.parseToJsonElement(input.readNBytes(MAX_METADATA_BYTES).decodeToString()).jsonObject

        fun JsonElement.text() = (this as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content
        fun text(key: String) = json[key]?.text()?.takeIf { it.isNotBlank() }
        val genre = json["genre"]
        return Details(
            author = text("author"),
            artist = text("artist"),
            description = text("description"),
            genre = if (genre is JsonArray) {
                genre.mapNotNull { it.text() }.joinToString().takeIf { it.isNotEmpty() }
            } else {
                text("genre")
            },
            status = text("status")?.toIntOrNull(),
        )
    }

    companion object {
        const val PACKAGE_NAME = "rie_zel.komakit.local"
        const val NAME = "Local source"
        const val ID = 0L
        const val FILE_PREFIX = "file://"
        const val PAGE_SIZE = 50
        const val CACHED_ARCHIVES = 10

        private const val MAX_ARCHIVE_BYTES = 2L * 1024 * 1024 * 1024
        private const val MAX_ARCHIVE_ENTRIES = 5000
        private const val MAX_METADATA_BYTES = 1024 * 1024
        private const val COMIC_INFO = "ComicInfo.xml"
        private const val DETAILS_JSON = "details.json"

        private val IMAGE_EXTENSIONS = setOf("jpg", "jpeg", "png", "webp", "avif", "gif")
        private val ARCHIVE_EXTENSIONS = setOf("cbz", "zip")
        private val CACHE_KEY = Regex("[0-9a-f]{64}")

        private val COMIC_INFO_STATUS = mapOf(
            "ongoing" to SManga.ONGOING,
            "completed" to SManga.COMPLETED,
            "licensed" to SManga.LICENSED,
            "publishing finished" to SManga.PUBLISHING_FINISHED,
            "cancelled" to SManga.CANCELLED,
            "on hiatus" to SManga.ON_HIATUS,
        )

        private val NUMBER_AFTER_MARKER = Regex("(?i)(?:(?<![a-z])ch(?:apter)?|#)[ ._-]*(\\d+(?:\\.\\d+)?)")
        private val NUMBER = Regex("\\d+(?:\\.\\d+)?")

        internal fun chapterNumber(name: String): Float {
            val number = NUMBER_AFTER_MARKER.find(name)?.groupValues?.get(1) ?: NUMBER.findAll(name).lastOrNull()?.value
            return number?.toFloatOrNull() ?: -1f
        }

        /** Case-insensitive, with runs of digits compared by value: `2` before `10`. */
        internal val NATURAL_ORDER = Comparator<String> { a, b ->
            var i = 0
            var j = 0
            var result = 0
            while (result == 0 && i < a.length && j < b.length) {
                if (a[i].isDigit() && b[j].isDigit()) {
                    val x = a.substring(i).takeWhile { it.isDigit() }
                    val y = b.substring(j).takeWhile { it.isDigit() }
                    i += x.length
                    j += y.length
                    val p = x.trimStart('0')
                    val q = y.trimStart('0')
                    result = if (p.length != q.length) p.length.compareTo(q.length) else p.compareTo(q)
                } else {
                    result = a[i++].lowercaseChar().compareTo(b[j++].lowercaseChar())
                }
            }
            when {
                result != 0 -> result
                else -> (a.length - i).compareTo(b.length - j).takeIf { it != 0 } ?: a.compareTo(b)
            }
        }
    }
}
