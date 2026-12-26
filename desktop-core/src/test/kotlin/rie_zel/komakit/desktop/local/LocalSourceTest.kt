package rie_zel.komakit.desktop.local

import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import rie_zel.komakit.desktop.DesktopRuntime
import rie_zel.komakit.desktop.SidecarServer
import java.io.File
import java.nio.file.Files
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class LocalSourceTest {

    @TempDir
    lateinit var tempDir: File

    private lateinit var runtime: DesktopRuntime
    private lateinit var source: LocalSource
    private lateinit var root: File

    @BeforeEach
    fun setUp() {
        runtime = DesktopRuntime(File(tempDir, "home"))
        source = runtime.localSource
        root = source.folder().first
    }

    @AfterEach
    fun tearDown() {
        runtime.close()
    }

    private fun image(path: String, base: File = root): File = File(base, path).apply {
        parentFile.mkdirs()
        writeText(path)
    }

    private fun zip(path: String, vararg entries: String): File {
        val file = File(root, path).apply { parentFile.mkdirs() }
        ZipOutputStream(file.outputStream()).use { out ->
            entries.forEach {
                out.putNextEntry(ZipEntry(it))
                out.write(it.toByteArray())
                out.closeEntry()
            }
        }
        return file
    }

    private fun manga(url: String) = SManga.create().apply { this.url = url }

    private fun chapter(url: String) = SChapter.create().apply {
        this.url = url
        name = ""
    }

    private fun popular(page: Int = 1) = runBlocking { source.getPopularManga(page) }

    private fun update(url: String) = runBlocking {
        source.getMangaUpdate(manga(url), emptyList(), fetchDetails = true, fetchChapters = true)
    }

    private fun pages(url: String) = runBlocking { source.getPageList(chapter(url)) }

    private fun contents(url: String) = pages(url).map { File(it.imageUrl!!.removePrefix("file://")).readText() }

    @Test
    fun `natural order ignores case and compares numbers by value`() {
        val sorted = listOf("Ch 10", "ch 2", "Ch 1", "b", "A", "Ch 002.5").sortedWith(LocalSource.NATURAL_ORDER)
        assertEquals(listOf("A", "b", "Ch 1", "ch 2", "Ch 002.5", "Ch 10"), sorted)
    }

    @Test
    fun `chapter numbers come from the marker or the last number`() {
        val cases = mapOf(
            "Vol 2 Ch. 12.5" to 12.5f,
            "Chapter 7 - 100 nights" to 7f,
            "#3" to 3f,
            "Season 2 - 15" to 15f,
            "March 2024 14" to 14f,
            "Oneshot" to -1f,
        )
        cases.forEach { (name, number) -> assertEquals(number, LocalSource.chapterNumber(name), name) }
    }

    @Test
    fun `lists titles, skipping hidden and empty folders, fifty per page`() {
        (1..51).forEach { image("Title $it/Ch 1/1.jpg") }
        image(".hidden/Ch 1/1.jpg")
        File(root, "Empty/Ch 1").mkdirs()

        val first = popular()
        assertEquals(50, first.mangas.size)
        assertTrue(first.hasNextPage)
        assertEquals(listOf("Title 1", "Title 2"), first.mangas.take(2).map { it.url })
        val second = popular(2)
        assertEquals(listOf("Title 51"), second.mangas.map { it.title })
        assertFalse(second.hasNextPage)
    }

    @Test
    fun `latest is newest first and search matches any case`() {
        image("Alpha/1/1.jpg")
        image("Beta/1/1.jpg")
        File(root, "Alpha").setLastModified(1_000_000)
        File(root, "Beta").setLastModified(2_000_000)

        runBlocking {
            assertEquals(listOf("Beta", "Alpha"), source.getLatestUpdates(1).mangas.map { it.url })
            assertEquals(listOf("Alpha"), source.getSearchManga(1, "LPH", source.getFilterList()).mangas.map { it.url })
        }
    }

    @Test
    fun `folder and archive chapters are listed newest first with their pages`() {
        image("Title/Ch 2/10.jpg")
        image("Title/Ch 2/9.jpg")
        image("Title/Ch 2/notes.txt")
        zip("Title/Ch 10.cbz", "b/10.png", "b/2.png", "__MACOSX/b/2.png", "../../evil.png", "readme.txt")

        val chapters = update("Title").chapters
        assertEquals(listOf("Ch 10", "Ch 2"), chapters.map { it.name })
        assertEquals(listOf("Title/Ch 10.cbz", "Title/Ch 2"), chapters.map { it.url })
        assertEquals(listOf(10f, 2f), chapters.map { it.chapter_number })
        assertTrue(chapters.all { it.date_upload > 0 })

        assertEquals(listOf("Title/Ch 2/9.jpg", "Title/Ch 2/10.jpg"), contents("Title/Ch 2"))
        assertEquals(listOf("b/2.png", "b/10.png"), contents("Title/Ch 10.cbz"))
        val extracted = pages("Title/Ch 10.cbz").map { File(it.imageUrl!!.removePrefix("file://")) }
        assertEquals(listOf("0000.png", "0001.png"), extracted.map { it.name })
        assertFalse(File(tempDir, "evil.png").exists())
    }

    @Test
    fun `images directly in the title folder are one chapter`() {
        image("Loose/cover.jpg")
        image("Loose/2.jpg")
        image("Loose/1.jpg")

        val update = update("Loose")
        assertEquals(listOf("Loose"), update.chapters.map { it.url })
        assertEquals(listOf("Loose"), update.chapters.map { it.name })
        assertEquals(listOf("Loose/1.jpg", "Loose/2.jpg"), contents("Loose"))
    }

    @Test
    fun `cover is the cover file, else the first page of the first chapter`() {
        image("Named/cover.webp")
        image("Named/1/1.jpg")
        image("Folder/Ch 2/1.jpg")
        image("Folder/Ch 1/1.jpg")
        zip("Zipped/1.cbz", "2.jpg", "1.jpg")

        val covers = popular().mangas.associate { it.url to File(it.thumbnail_url!!.removePrefix("file://")) }
        assertEquals("cover.webp", covers.getValue("Named").name)
        assertEquals("Folder/Ch 1/1.jpg", covers.getValue("Folder").readText())
        assertEquals("1.jpg", covers.getValue("Zipped").readText())
    }

    @Test
    fun `details come from ComicInfo, then details json`() {
        image("Xml/1/1.jpg")
        File(root, "Xml/ComicInfo.xml").writeText(
            "<ComicInfo><Writer>W</Writer><Penciller>P</Penciller><Summary>S</Summary><Genre>Action</Genre>" +
                "<PublishingStatusTachiyomi>On hiatus</PublishingStatusTachiyomi></ComicInfo>",
        )
        image("Json/1/1.jpg")
        File(root, "Json/ComicInfo.xml").writeText("<ComicInfo><broken")
        File(root, "Json/details.json").writeText("""{"author":"A","genre":["x","y"],"status":"2"}""")

        val xml = update("Xml").manga
        assertEquals(listOf("W", "P", "S", "Action"), listOf(xml.author, xml.artist, xml.description, xml.genre))
        assertEquals(SManga.ON_HIATUS, xml.status)
        val json = update("Json").manga
        assertEquals("A", json.author)
        assertEquals("x, y", json.genre)
        assertEquals(SManga.COMPLETED, json.status)
    }

    @Test
    fun `broken archive and metadata do not hide the title`() {
        File(root, "Broken").mkdirs()
        File(root, "Broken/1.cbz").writeText("not a zip")
        File(root, "Broken/ComicInfo.xml").writeText("nonsense")

        assertEquals(listOf("Broken"), popular().mangas.map { it.url })
        assertEquals(1, update("Broken").chapters.size)
        assertThrows(Exception::class.java) { pages("Broken/1.cbz") }
        assertEquals(emptyList<String>(), File(runtime.homeDir, "local-cache").list().orEmpty().toList() - "covers")
    }

    @Test
    fun `archive over a size cap leaves nothing in the cache`() {
        zip("Big/1.cbz", "page-one.jpg", "page-two.jpg")
        for (capped in listOf(
            LocalSource(runtime.homeDir, maxEntryBytes = 4),
            LocalSource(runtime.homeDir, maxArchiveBytes = 20),
        )) {
            assertThrows(IllegalStateException::class.java) {
                runBlocking { capped.getPageList(chapter("Big/1.cbz")) }
            }
        }
        assertEquals(emptyList<String>(), File(runtime.homeDir, "local-cache").list()?.toList())
    }

    @Test
    fun `only the most recently used archives stay extracted`() {
        repeat(12) {
            zip("Many/$it.cbz", "1.jpg")
            pages("Many/$it.cbz")
        }
        assertEquals(LocalSource.CACHED_ARCHIVES, File(runtime.homeDir, "local-cache").list()?.size)
    }

    @Test
    fun `urls cannot escape the local folder`() {
        val outside = File(tempDir, "outside")
        image("secret/1.jpg", outside)
        image("Title/1/1.jpg")
        Files.createSymbolicLink(File(root, "Link").toPath(), outside.toPath())
        Files.createSymbolicLink(File(root, "Title/2").toPath(), File(outside, "secret").toPath())

        assertEquals(listOf("Title"), popular().mangas.map { it.url })
        assertEquals(listOf("1"), update("Title").chapters.map { it.name })
        for (url in listOf("..", "../outside", "..\\outside", "C:\\outside\\secret", outside.absolutePath, "Link", "")) {
            assertThrows(IllegalArgumentException::class.java, { update(url) }, url)
        }
        for (url in listOf("Title/..", "Title/2", "Link/secret", "../outside/secret", "Title\\..\\outside", "Title/1/1.jpg")) {
            assertThrows(IllegalArgumentException::class.java, { pages(url) }, url)
        }
    }

    @Test
    fun `file urls are served only for the local source and only from its folders`() {
        val page = image("Title/1/1.jpg")
        val outside = image("x.jpg", File(tempDir, "outside"))
        Files.createSymbolicLink(File(root, "Title/1/2.jpg").toPath(), outside.toPath())

        fun fetch(path: String, pkg: String = LocalSource.PACKAGE_NAME) =
            dispatch("ext.fetch_image", "url" to "file://$path", "packageName" to pkg, "sourceId" to "0")

        assertEquals(page.absolutePath, fetch(page.absolutePath).jsonObject["path"]?.jsonPrimitive?.content)
        for (path in listOf(outside.absolutePath, "${root.absolutePath}/Title/1/2.jpg", "/etc/hostname")) {
            assertThrows(IllegalArgumentException::class.java, { fetch(path) }, path)
        }
        assertThrows(IllegalArgumentException::class.java) { fetch(page.absolutePath, "a.b") }
    }

    @Test
    fun `local source is listed first, loads, and cannot be uninstalled`() {
        val first = dispatch("ext.list").jsonArray.first().jsonObject
        assertEquals(LocalSource.PACKAGE_NAME, first["packageName"]?.jsonPrimitive?.content)
        assertEquals("true", first["builtIn"]?.jsonPrimitive?.content)
        assertEquals("true", first["loaded"]?.jsonPrimitive?.content)
        assertEquals(first, dispatch("ext.load", "packageName" to LocalSource.PACKAGE_NAME))
        assertThrows(IllegalArgumentException::class.java) {
            dispatch("ext.uninstall", "packageName" to LocalSource.PACKAGE_NAME)
        }
    }

    @Test
    fun `set_dir persists, rejects non-folders and resets`() {
        val other = File(tempDir, "other").apply { mkdirs() }
        image("Elsewhere/1/1.jpg", other)

        val set = dispatch("local.set_dir", "path" to other.absolutePath).jsonObject
        assertEquals("false", set["isDefault"]?.jsonPrimitive?.content)
        assertEquals(other.absolutePath, LocalSource(runtime.homeDir).folder().first.absolutePath)
        assertEquals(listOf("Elsewhere"), popular().mangas.map { it.url })

        for (bad in listOf("relative", File(tempDir, "missing").absolutePath, image("f.jpg").absolutePath)) {
            assertThrows(IllegalArgumentException::class.java, { dispatch("local.set_dir", "path" to bad) }, bad)
        }
        val reset = dispatch("local.set_dir").jsonObject
        assertEquals("true", reset["isDefault"]?.jsonPrimitive?.content)
        assertEquals(root.absolutePath, reset["path"]?.jsonPrimitive?.content)
    }

    private fun dispatch(method: String, vararg params: Pair<String, String>): JsonElement = runBlocking {
        SidecarServer.dispatch(
            runtime,
            mutableMapOf(),
            mutableMapOf(),
            method,
            buildJsonObject { params.forEach { put(it.first, it.second) } },
        )
    }
}
