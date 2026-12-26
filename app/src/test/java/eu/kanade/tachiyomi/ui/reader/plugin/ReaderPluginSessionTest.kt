package eu.kanade.tachiyomi.ui.reader.plugin

import eu.kanade.tachiyomi.ui.reader.model.InsertPage
import eu.kanade.tachiyomi.ui.reader.model.ReaderChapter
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import eu.kanade.tachiyomi.ui.reader.setting.ReadingMode
import io.kotest.matchers.shouldBe
import io.mockk.mockk
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.model.ContentType

class ReaderPluginSessionTest {

    @Test
    fun `pager modes are manga and continuous modes are webtoon`() {
        contentTypeFor(ReadingMode.LEFT_TO_RIGHT.flagValue) shouldBe ContentType.MANGA
        contentTypeFor(ReadingMode.RIGHT_TO_LEFT.flagValue) shouldBe ContentType.MANGA
        contentTypeFor(ReadingMode.VERTICAL.flagValue) shouldBe ContentType.MANGA
        contentTypeFor(ReadingMode.WEBTOON.flagValue) shouldBe ContentType.WEBTOON
        contentTypeFor(ReadingMode.CONTINUOUS_VERTICAL.flagValue) shouldBe ContentType.WEBTOON
    }

    private val pages = List(5) { ReaderPage(it) }

    @Test
    fun `window is the next pages after the current one`() {
        prefetchWindow(pages, pages[1], 2) shouldBe listOf(pages[2], pages[3])
    }

    @Test
    fun `window stops at the end of the chapter`() {
        prefetchWindow(pages, pages[3], 5) shouldBe listOf(pages[4])
        prefetchWindow(pages, pages[4], 3) shouldBe emptyList()
    }

    @Test
    fun `size zero or unknown page gives an empty window`() {
        prefetchWindow(pages, pages[0], 0) shouldBe emptyList()
        prefetchWindow(pages, ReaderPage(9), 3) shouldBe emptyList()
    }

    @Test
    fun `insert pages are skipped`() {
        val parent = pages[1].apply { chapter = mockk<ReaderChapter>() }
        val insert = InsertPage(parent)
        val withInsert = listOf(pages[0], parent, insert, pages[2], pages[3])

        prefetchWindow(withInsert, pages[0], 3) shouldBe listOf(parent, pages[2], pages[3])
    }

    @Test
    fun `shouldAutoEnableForCategories handles empty, matching, non-matching and uncategorized`() {
        shouldAutoEnableForCategories(emptySet(), setOf("1")) shouldBe true
        shouldAutoEnableForCategories(emptySet(), setOf("0")) shouldBe true
        shouldAutoEnableForCategories(setOf("1", "2"), setOf("2", "3")) shouldBe true
        shouldAutoEnableForCategories(setOf("1", "2"), setOf("3")) shouldBe false
        shouldAutoEnableForCategories(setOf("0"), setOf("0")) shouldBe true
        shouldAutoEnableForCategories(setOf("1"), setOf("0")) shouldBe false
    }
}
