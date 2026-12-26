package eu.kanade.tachiyomi.ui.reader.plugin

import eu.kanade.tachiyomi.data.database.models.Chapter
import eu.kanade.tachiyomi.ui.reader.model.InsertPage
import eu.kanade.tachiyomi.ui.reader.model.ReaderChapter
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import eu.kanade.tachiyomi.ui.reader.setting.ReadingMode
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.SessionContext
import tachiyomi.domain.manga.model.Manga

fun contentTypeFor(readingMode: Int): ContentType =
    if (ReadingMode.isPagerType(readingMode)) ContentType.MANGA else ContentType.WEBTOON

/** Null while the chapter has no id yet. */
fun sessionContext(manga: Manga, chapter: Chapter, contentType: ContentType, incognito: Boolean): SessionContext? {
    val chapterId = chapter.id ?: return null
    return SessionContext(
        contentType = contentType,
        mangaId = manga.id,
        chapterId = chapterId,
        sourceId = manga.source,
        mangaTitle = manga.title,
        chapterName = chapter.name,
        chapterNumber = chapter.chapter_number.toDouble(),
        coverUrl = manga.thumbnailUrl,
        incognito = incognito,
    )
}

fun pageContext(
    manga: Manga,
    readerChapter: ReaderChapter,
    page: ReaderPage,
    contentType: ContentType,
    sourceLanguage: String?,
    width: Int = 0,
    height: Int = 0,
): PageContext? {
    val chapterId = readerChapter.chapter.id ?: return null
    return PageContext(
        contentType = contentType,
        mangaId = manga.id,
        chapterId = chapterId,
        sourceId = manga.source,
        pageIndex = page.index,
        pageCount = readerChapter.pages?.size ?: 0,
        imageUrl = page.imageUrl,
        imageWidth = width,
        imageHeight = height,
        sourceLanguage = sourceLanguage,
    )
}

/** The next [size] real pages after [current] in the same chapter. */
fun prefetchWindow(pages: List<ReaderPage>, current: ReaderPage, size: Int): List<ReaderPage> {
    if (size <= 0) return emptyList()
    val start = pages.indexOf(current)
    if (start < 0) return emptyList()
    return pages.asSequence().drop(start + 1).filter { it !is InsertPage }.take(size).toList()
}

/** Whether an overlay plugin with [selectedCategoryIds] should auto-enable for [mangaCategoryIds]. */
fun shouldAutoEnableForCategories(selectedCategoryIds: Set<String>, mangaCategoryIds: Set<String>): Boolean =
    selectedCategoryIds.isEmpty() || mangaCategoryIds.any { it in selectedCategoryIds }
