package eu.kanade.tachiyomi.ui.reader.plugin

import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import io.kotest.matchers.collections.shouldHaveSize
import io.kotest.matchers.shouldBe
import io.kotest.matchers.types.shouldBeInstanceOf
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.NormalizedRect
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.host.PluginHandle
import java.io.ByteArrayInputStream

@OptIn(ExperimentalCoroutinesApi::class)
class PluginOverlayControllerTest {

    private class FakePlugin : ReaderOverlayPlugin {
        val processed = mutableListOf<Int>()
        val forceRefreshes = mutableListOf<Boolean>()
        var prefetchCalls = 0
        var failure: Exception? = null
        var failFirstWith: Exception? = null
        var processPageFn: (suspend (PageContext, PageImage) -> OverlayResult)? = null

        override suspend fun processPage(page: PageContext, image: PageImage): OverlayResult {
            processed += page.pageIndex
            forceRefreshes += page.forceRefresh
            processPageFn?.let { return it(page, image) }
            failFirstWith?.let {
                failFirstWith = null
                throw it
            }
            failure?.let { throw it }
            return OverlayResult(listOf(box("a", "text ${page.pageIndex}")))
        }

        override suspend fun onPagePrefetch(pages: List<PageContext>) {
            prefetchCalls++
        }

        override suspend fun onBoxTapped(page: PageContext, box: OverlayBox) = box.copy(translatedText = "again")
    }

    private fun handle(plugin: ReaderOverlayPlugin, id: String = "p") =
        PluginHandle(id, PluginDescriptor(id = id, name = id), plugin)

    private fun TestScope.controller(
        plugin: FakePlugin,
        maxEntries: Int = 48,
    ) = PluginOverlayController(
        handlesFor = { flowOf(listOf(handle(plugin))) },
        scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
        ioDispatcher = UnconfinedTestDispatcher(testScheduler),
        decode = { _, _ -> null },
        maxEntries = maxEntries,
    )

    private fun page(index: Int, withStream: Boolean = true) = ReaderPage(
        index,
        stream = if (withStream) ({ ByteArrayInputStream(byteArrayOf(1, 2, 3)) }) else null,
    )

    private fun context(index: Int) = PageContext(ContentType.MANGA, 1, 10, 100, index)

    /** Collects [flow] until the scheduler is idle, then stops, so the upstream can shut down. */
    private suspend fun TestScope.settle(flow: StateFlow<PageOverlayState>): PageOverlayState {
        val job = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()
        job.cancel()
        advanceTimeBy(STOP_TIMEOUT_MS + 1) // lets the page flow's sharing timeout elapse
        return flow.value
    }

    @Test
    fun `processes a page once per key`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val page = page(0)

        settle(controller.overlay(page) { context(0) }).shouldBeInstanceOf<PageOverlayState.Ready>()
        settle(controller.overlay(page(0)) { context(0) }).shouldBeInstanceOf<PageOverlayState.Ready>()

        plugin.processed shouldBe listOf(0)
    }

    @Test
    fun `toggle off hides and on restores without processing again`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val flow = controller.overlay(page(0)) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()
        flow.value.shouldBeInstanceOf<PageOverlayState.Ready>()

        controller.toggleVisible()
        advanceUntilIdle()
        flow.value shouldBe PageOverlayState.Hidden
        controller.barState.value.visible shouldBe false

        controller.toggleVisible()
        advanceUntilIdle()
        flow.value.shouldBeInstanceOf<PageOverlayState.Ready>()
        plugin.processed shouldHaveSize 1
    }

    @Test
    fun `invalidatePlugin drops only that plugin and re-runs the visible page`() = runTest {
        val first = FakePlugin()
        val second = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { flowOf(listOf(handle(first, "p"), handle(second, "q"))) },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
        )
        val flow = controller.overlay(page(0)) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()
        first.processed shouldBe listOf(0)
        second.processed shouldBe listOf(0)

        controller.invalidatePlugin("p")
        advanceUntilIdle()

        first.processed shouldBe listOf(0, 0)
        second.processed shouldBe listOf(0)
        flow.value.shouldBeInstanceOf<PageOverlayState.Ready>()
    }

    @Test
    fun `plugin exception becomes Failed`() = runTest {
        val plugin = FakePlugin().apply { failure = PluginException.Timeout("processPage") }
        val controller = controller(plugin)

        val state = settle(controller.overlay(page(0)) { context(0) })

        state.shouldBeInstanceOf<PageOverlayState.Failed>()
    }

    @Test
    fun `page without stream is Processing and not sent to the plugin`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)

        settle(controller.overlay(page(0, withStream = false)) { context(0) }) shouldBe PageOverlayState.Processing

        plugin.processed shouldHaveSize 0
    }

    @Test
    fun `prefetch hints once per window and queues processing`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val window = listOf(page(1) to context(1), page(2) to context(2))

        controller.prefetch(window)
        controller.prefetch(window)
        advanceUntilIdle()

        plugin.prefetchCalls shouldBe 1
        plugin.processed.sorted() shouldBe listOf(1, 2)

        controller.prefetch(listOf(page(3) to context(3)))
        advanceUntilIdle()
        plugin.prefetchCalls shouldBe 2
    }

    @Test
    fun `retranslate replaces the box in the cache`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val flow = controller.overlay(page(0)) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()
        val original = (flow.value as PageOverlayState.Ready).boxes.single()

        val replaced = controller.retranslate(original)
        advanceUntilIdle()

        replaced?.box?.translatedText shouldBe "again"
        (flow.value as PageOverlayState.Ready).boxes.single().box.translatedText shouldBe "again"
    }

    @Test
    fun `content type switch drops the handles`() = runTest {
        val plugin = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { type ->
                flowOf(if (type == ContentType.MANGA) listOf(handle(plugin)) else emptyList())
            },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
        )
        advanceUntilIdle()
        controller.barState.value.available shouldBe true

        controller.setContentType(ContentType.WEBTOON)
        advanceUntilIdle()

        controller.barState.value.available shouldBe false
    }

    @Test
    fun `the least recently used entry is evicted`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin, maxEntries = 2)

        for (i in 0..2) settle(controller.overlay(page(i)) { context(i) })
        plugin.processed shouldBe listOf(0, 1, 2)

        settle(controller.overlay(page(2)) { context(2) }) // still cached
        plugin.processed shouldHaveSize 3

        settle(controller.overlay(page(0)) { context(0) }) // evicted, runs again
        plugin.processed shouldBe listOf(0, 1, 2, 0)
    }

    @Test
    fun `remote CANCELLED error is retried once instead of sticking in Failed`() = runTest {
        val plugin = FakePlugin().apply {
            failFirstWith = PluginException.Remote(PluginErrors.CANCELLED, "Cancelled")
        }
        val controller = controller(plugin)

        val state = settle(controller.overlay(page(0)) { context(0) })
        plugin.processed shouldBe listOf(0, 0)
        val ready = state.shouldBeInstanceOf<PageOverlayState.Ready>()
        ready.boxes.single().box.originalText shouldBe "text 0"
    }

    @Test
    fun `invalidatePage drops only that page and re-runs it`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val flow0 = controller.overlay(page(0)) { context(0) }
        val flow1 = controller.overlay(page(1)) { context(1) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow0.collect {} }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow1.collect {} }
        advanceUntilIdle()
        plugin.processed shouldBe listOf(0, 1)

        controller.invalidatePage(chapterId = 10, pageIndex = 0)
        advanceUntilIdle()

        plugin.processed shouldBe listOf(0, 1, 0)
        plugin.forceRefreshes shouldBe listOf(false, false, true)
        flow0.value.shouldBeInstanceOf<PageOverlayState.Ready>()
        flow1.value.shouldBeInstanceOf<PageOverlayState.Ready>()
    }

    @Test
    fun `prefetchChapter with already-cached pages does not crash on launched lateinit`() = runTest {
        val plugin = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { flowOf(listOf(handle(plugin))) },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
            isChapterPrefetchEnabled = { true },
        )
        val p0 = page(0)
        settle(controller.overlay(p0) { context(0) })

        controller.prefetchChapter(chapterId = 10, pages = listOf(p0)) { context(it.index) }
        advanceUntilIdle()
        controller.prefetchProgress.value shouldBe null
    }

    @Test
    fun `suppressed plugin emits Hidden and skips processPage, onPagePrefetch and prefetchChapter`() = runTest {
        val plugin = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { flowOf(listOf(handle(plugin, "p"))) },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
            isChapterPrefetchEnabled = { true },
            initialSuppressedPlugins = setOf("p"),
        )
        val p0 = page(0)
        val flow = controller.overlay(p0) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()

        flow.value shouldBe PageOverlayState.Hidden
        controller.barState.value.available shouldBe true
        controller.prefetch(listOf(page(1) to context(1)))
        controller.prefetchChapter(chapterId = 10, pages = listOf(p0)) { context(it.index) }
        advanceUntilIdle()

        plugin.processed shouldHaveSize 0
        plugin.prefetchCalls shouldBe 0
    }

    @Test
    fun `unsuppressing a suppressed plugin triggers processPage`() = runTest {
        val plugin = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { flowOf(listOf(handle(plugin, "p"))) },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
            initialSuppressedPlugins = setOf("p"),
        )
        val flow = controller.overlay(page(0)) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()
        flow.value shouldBe PageOverlayState.Hidden
        plugin.processed shouldHaveSize 0

        controller.setPluginSuppressed("p", false)
        advanceUntilIdle()

        flow.value.shouldBeInstanceOf<PageOverlayState.Ready>()
        plugin.processed shouldBe listOf(0)
    }

    @Test
    fun `suppressing one of two plugins leaves the other active`() = runTest {
        val first = FakePlugin()
        val second = FakePlugin()
        val controller = PluginOverlayController(
            handlesFor = { flowOf(listOf(handle(first, "p"), handle(second, "q"))) },
            scope = backgroundScope + UnconfinedTestDispatcher(testScheduler),
            ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            decode = { _, _ -> null },
            initialSuppressedPlugins = setOf("p"),
        )
        val flow = controller.overlay(page(0)) { context(0) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow.collect {} }
        advanceUntilIdle()

        first.processed shouldHaveSize 0
        second.processed shouldBe listOf(0)
        val ready = flow.value.shouldBeInstanceOf<PageOverlayState.Ready>()
        ready.boxes.single().pluginId shouldBe "q"
    }

    @Test
    fun `partial overlay result sets Ready partial true and increments failedCount`() = runTest {
        val plugin = FakePlugin().apply {
            processPageFn = { page, _ ->
                OverlayResult(listOf(box("a", "text ${page.pageIndex}")), partial = true)
            }
        }
        val controller = controller(plugin)

        val state = settle(controller.overlay(page(0)) { context(0) })
        advanceUntilIdle()

        val ready = state.shouldBeInstanceOf<PageOverlayState.Ready>()
        ready.partial shouldBe true
        controller.barState.value.failedCount shouldBe 1
    }

    @Test
    fun `retryFailedPages evicts and reruns only failed and partial pages prioritizing visible`() = runTest {
        val attempts = mutableMapOf<Int, Int>()
        val plugin = FakePlugin().apply {
            processPageFn = { page, _ ->
                val attempt = (attempts[page.pageIndex] ?: 0) + 1
                attempts[page.pageIndex] = attempt
                when (page.pageIndex) {
                    0 -> OverlayResult(listOf(box("a", "ok 0")), partial = false)
                    1 -> if (attempt == 1) {
                        throw PluginException.Timeout("processPage")
                    } else {
                        OverlayResult(listOf(box("a", "recovered 1")), partial = false)
                    }
                    2 -> OverlayResult(listOf(box("a", "partial 2")), partial = attempt == 1)
                    else -> OverlayResult(listOf(box("a", "ok ${page.pageIndex}")))
                }
            }
        }
        val controller = controller(plugin)
        val pages = (0..2).map { page(it) }

        pages.forEach { p -> settle(controller.overlay(p) { context(p.index) }) }
        advanceUntilIdle()

        plugin.processed shouldBe listOf(0, 1, 2)
        controller.barState.value.failedCount shouldBe 2

        plugin.processed.clear()
        plugin.forceRefreshes.clear()

        val queued = controller.retryFailedPages(
            chapterId = 10,
            pages = pages,
            visibleIndices = setOf(2),
            contextFor = { context(it.index) },
        )
        advanceUntilIdle()

        queued shouldBe 2
        plugin.processed shouldBe listOf(2, 1)
        plugin.forceRefreshes shouldBe listOf(true, true)
        controller.barState.value.failedCount shouldBe 0
    }

    @Test
    fun `retryFailedPages returns 0 when all pages succeeded cleanly`() = runTest {
        val plugin = FakePlugin()
        val controller = controller(plugin)
        val pages = listOf(page(0), page(1))

        pages.forEach { p -> settle(controller.overlay(p) { context(p.index) }) }
        advanceUntilIdle()
        controller.barState.value.failedCount shouldBe 0

        plugin.processed.clear()
        val queued = controller.retryFailedPages(
            chapterId = 10,
            pages = pages,
            contextFor = { context(it.index) },
        )
        advanceUntilIdle()

        queued shouldBe 0
        plugin.processed shouldHaveSize 0
    }

    @Test
    fun `invalidatePage on partial or failed page retries with forceRefresh and clears failedCount`() = runTest {
        var failOrPartial = true
        val plugin = FakePlugin().apply {
            processPageFn = { page, _ ->
                if (page.pageIndex == 0 && failOrPartial) {
                    throw PluginException.Timeout("processPage")
                } else if (page.pageIndex == 1 && failOrPartial) {
                    OverlayResult(listOf(box("a", "partial 1")), partial = true)
                } else {
                    OverlayResult(listOf(box("a", "ok ${page.pageIndex}")), partial = false)
                }
            }
        }
        val controller = controller(plugin)
        val flow0 = controller.overlay(page(0)) { context(0) }
        val flow1 = controller.overlay(page(1)) { context(1) }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow0.collect {} }
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { flow1.collect {} }
        advanceUntilIdle()

        flow0.value.shouldBeInstanceOf<PageOverlayState.Failed>()
        (flow1.value as PageOverlayState.Ready).partial shouldBe true
        controller.barState.value.failedCount shouldBe 2

        failOrPartial = false
        plugin.forceRefreshes.clear()

        controller.invalidatePage(chapterId = 10, pageIndex = 0)
        advanceUntilIdle()
        (flow0.value as PageOverlayState.Ready).partial shouldBe false
        controller.barState.value.failedCount shouldBe 1

        controller.invalidatePage(chapterId = 10, pageIndex = 1)
        advanceUntilIdle()
        (flow1.value as PageOverlayState.Ready).partial shouldBe false
        controller.barState.value.failedCount shouldBe 0
        plugin.forceRefreshes shouldBe listOf(true, true)
    }

    private companion object {
        const val STOP_TIMEOUT_MS = 5_000L

        fun box(id: String, text: String) = OverlayBox(id, NormalizedRect(0.1f, 0.1f, 0.5f, 0.5f), text)
    }
}
