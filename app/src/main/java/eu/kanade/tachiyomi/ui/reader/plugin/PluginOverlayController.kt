package eu.kanade.tachiyomi.ui.reader.plugin

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import logcat.LogPriority
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.model.BlobRef
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.host.PluginHandle
import tachiyomi.core.common.util.system.logcat
import java.util.IdentityHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Runs the reader overlay plugins for one reader session: processing, an in-memory LRU cache of
 * results keyed by [OverlayPageKey], prefetch and box re-translation. Never throws to the UI.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class PluginOverlayController(
    handlesFor: (ContentType) -> Flow<List<PluginHandle<ReaderOverlayPlugin>>>,
    private val scope: CoroutineScope,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val decode: (ByteArray, BlobRef) -> Bitmap? = ::decodeBlob,
    private val maxEntries: Int = MAX_ENTRIES,
    private val maxBytes: Long = MAX_BYTES,
    private val isChapterPrefetchEnabled: (String) -> Boolean = { false },
    initialSuppressedPlugins: Set<String> = emptySet(),
) {

    private val contentType = MutableStateFlow(ContentType.MANGA)
    private val visible = MutableStateFlow(true)
    private val suppressedPlugins = MutableStateFlow(initialSuppressedPlugins)

    /** Bumped on every cache change so page flows re-merge. */
    private val version = MutableStateFlow(0)

    private val handles: StateFlow<List<PluginHandle<ReaderOverlayPlugin>>> = contentType
        .flatMapLatest { handlesFor(it) }
        .stateIn(scope, SharingStarted.Eagerly, emptyList())

    private val activeChapterId = MutableStateFlow<Long?>(null)

    private val lock = Any()

    private val mutablePrefetchProgress = MutableStateFlow<PrefetchProgress?>(null)
    val prefetchProgress: StateFlow<PrefetchProgress?> = mutablePrefetchProgress.asStateFlow()

    // Access-ordered: the eldest entry is the least recently used. Guarded by [lock].
    private val cache = LinkedHashMap<OverlayPageKey, Cached>(16, 0.75f, true)
    private val forceRefreshKeys = HashSet<OverlayPageKey>()
    private val pageFlows = IdentityHashMap<ReaderPage, StateFlow<PageOverlayState>>()
    private val gates = HashMap<String, Gate>()
    private var lastWindow: List<String> = emptyList()
    private var chapterPrefetchJob: Job? = null
    private var activeChapterPrefetchId: Long? = null

    val barState: StateFlow<PluginOverlayBarState> = combine(
        handles,
        visible,
        suppressedPlugins,
        version,
        activeChapterId,
    ) { current, shown, suppressed, _, chapterId ->
        val activeIds = current.asSequence().map { it.id }.filterNot { it in suppressed }.toSet()
        val failedCount = if (activeIds.isEmpty()) {
            0
        } else {
            synchronized(lock) {
                cache.entries.asSequence()
                    .filter { (key, entry) ->
                        key.pluginId in activeIds &&
                            (chapterId == null || key.chapterId == chapterId) &&
                            entry.needsRetry
                    }
                    .map { (key, _) -> key.chapterId to key.pageIndex }
                    .distinct()
                    .count()
            }
        }
        PluginOverlayBarState(available = current.isNotEmpty(), visible = shown, failedCount = failedCount)
    }.stateIn(scope, SharingStarted.Eagerly, PluginOverlayBarState())

    fun setContentType(type: ContentType) {
        contentType.value = type
    }

    fun toggleVisible() {
        visible.update { !it }
    }

    fun setPluginSuppressed(pluginId: String, suppressed: Boolean) {
        val changed = synchronized(lock) {
            val before = suppressedPlugins.value
            val after = if (suppressed) before + pluginId else before - pluginId
            suppressedPlugins.value = after
            before != after
        }
        if (changed && suppressed) {
            invalidatePlugin(pluginId)
        }
    }

    fun setSuppressedPlugins(pluginIds: Set<String>) {
        val newlySuppressed = synchronized(lock) {
            val before = suppressedPlugins.value
            suppressedPlugins.value = pluginIds
            pluginIds - before
        }
        newlySuppressed.forEach { invalidatePlugin(it) }
    }

    /**
     * The merged overlay state of [page] over all active plugins. [context] is called on the IO
     * dispatcher, once per subscription; processing starts at most once per plugin and page.
     */
    fun overlay(page: ReaderPage, context: () -> PageContext?): StateFlow<PageOverlayState> =
        synchronized(lock) { pageFlows.getOrPut(page) { buildPageFlow(page, context) } }

    /** Gives plugins a look-ahead and queues processing behind visible requests; once per distinct window. */
    fun prefetch(pages: List<Pair<ReaderPage, PageContext>>) {
        if (pages.isEmpty()) return
        val window = pages.map { it.second.pageKey }
        synchronized(lock) {
            if (window == lastWindow) return
            lastWindow = window
        }
        val contexts = pages.map { it.second }
        val suppressed = suppressedPlugins.value
        handles.value.filterNot { it.id in suppressed }.forEach { handle ->
            scope.launch(ioDispatcher) {
                try {
                    handle.api.onPagePrefetch(contexts)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    logcat(LogPriority.WARN, e) { "Plugin ${handle.id} prefetch hint failed" }
                }
            }
            pages.forEach { (page, ctx) -> if (page.stream != null) request(handle, page, ctx, visible = false) }
        }
    }

    /**
     * Schedules `processPage` for every page of [chapterId] when a plugin enables `prefetch_chapter`,
     * with bounded concurrency and chapter-scoped cancellation.
     */
    fun prefetchChapter(
        chapterId: Long,
        pages: List<ReaderPage>,
        contextFor: (ReaderPage) -> PageContext?,
    ) {
        if (pages.isEmpty()) return
        activeChapterId.value = chapterId
        if (chapterId == activeChapterPrefetchId && chapterPrefetchJob?.isActive == true) return
        chapterPrefetchJob?.cancel()
        activeChapterPrefetchId = chapterId
        val suppressed = suppressedPlugins.value
        val enabledHandles = handles.value.filter { it.id !in suppressed && isChapterPrefetchEnabled(it.id) }
        if (enabledHandles.isEmpty()) {
            mutablePrefetchProgress.value = null
            return
        }
        lateinit var launched: Job
        launched = scope.launch(ioDispatcher, start = CoroutineStart.LAZY) {
            try {
                val work = enabledHandles.flatMap { handle ->
                    pages.mapNotNull { page ->
                        val chapterIdForKey = runCatching { page.chapter.chapter.id }.getOrNull() ?: chapterId
                        val key = OverlayPageKey(handle.id, chapterIdForKey, page.index)
                        val alreadyDone = synchronized(lock) { cache[key] is Cached.Done }
                        if (alreadyDone) null else handle to page
                    }
                }
                if (work.isEmpty()) return@launch
                val total = work.size
                val completed = AtomicInteger(0)
                mutablePrefetchProgress.value = PrefetchProgress(0, total)
                val concurrency = Semaphore(CHAPTER_PREFETCH_CONCURRENCY)
                val startedJobs = ArrayList<Job>(work.size)
                try {
                    coroutineScope {
                        work.map { (handle, page) ->
                            async {
                                concurrency.withPermit {
                                    if (ensurePageStream(page)) {
                                        val ctx = contextFor(page)
                                        if (ctx != null) {
                                            val job = request(handle, page, ctx, visible = false)
                                            if (job != null) {
                                                synchronized(startedJobs) { startedJobs.add(job) }
                                                job.join()
                                            }
                                        }
                                    }
                                    val done = completed.incrementAndGet()
                                    mutablePrefetchProgress.value = PrefetchProgress(done, total)
                                }
                            }
                        }.awaitAll()
                    }
                } catch (e: CancellationException) {
                    synchronized(startedJobs) { startedJobs.toList() }.forEach { it.cancel() }
                    throw e
                }
            } finally {
                if (currentCoroutineContext()[Job] === launched) {
                    mutablePrefetchProgress.value = null
                }
            }
        }
        chapterPrefetchJob = launched
        launched.start()
    }

    private suspend fun ensurePageStream(page: ReaderPage): Boolean {
        if (page.stream != null) return true
        if (page.status is Page.State.Error) return false
        val loader = runCatching { page.chapter.pageLoader }.getOrNull() ?: return false
        if (loader.isLocal) return false
        val loadJob = scope.launch(ioDispatcher) { loader.loadPage(page) }
        try {
            page.statusFlow.first { it == Page.State.Ready || it is Page.State.Error }
        } finally {
            loadJob.cancel()
        }
        return page.stream != null
    }

    /**
     * Asks the owning plugin to replace [box] (e.g. re-translate it). A non-null result replaces
     * the box in the cache and is returned. Plugin failures propagate to the caller.
     */
    suspend fun retranslate(box: RenderBox): RenderBox? {
        val handle = handles.value.firstOrNull { it.id == box.pluginId } ?: return null
        val done = synchronized(lock) { cache[box.pageKey] as? Cached.Done } ?: return null
        val replacement = withContext(ioDispatcher) { handle.api.onBoxTapped(done.context, box.box) } ?: return null
        val updated = RenderBox(box.pluginId, box.pageKey, replacement, box.mask, box.patch)
        synchronized(lock) {
            val current = cache[box.pageKey] as? Cached.Done ?: return updated
            val boxes = current.boxes.map { if (it.box.id == box.box.id) updated else it }
            cache[box.pageKey] = current.copy(boxes = boxes)
        }
        version.update { it + 1 }
        return updated
    }

    /**
     * Evicts and re-processes only failed or partially translated pages for [chapterId] across
     * active (non-suppressed) overlay plugins, prioritizing [visibleIndices] first.
     * Returns the number of distinct failed/partial pages queued.
     */
    fun retryFailedPages(
        chapterId: Long,
        pages: List<ReaderPage>,
        visibleIndices: Set<Int> = emptySet(),
        contextFor: (ReaderPage) -> PageContext?,
    ): Int {
        activeChapterId.value = chapterId
        val suppressed = suppressedPlugins.value
        val activeHandles = handles.value.filterNot { it.id in suppressed }
        if (activeHandles.isEmpty()) return 0
        val handlesById = activeHandles.associateBy { it.id }

        val oldEntries = ArrayList<Cached>()
        val retryKeysByPage = LinkedHashMap<Int, MutableList<PluginHandle<ReaderOverlayPlugin>>>()
        synchronized(lock) {
            val matchingKeys = cache.entries
                .filter { (key, entry) ->
                    key.chapterId == chapterId &&
                        key.pluginId in handlesById &&
                        entry.needsRetry
                }
                .map { it.key }
            if (matchingKeys.isEmpty()) return 0
            for (key in matchingKeys) {
                cache.remove(key)?.let(oldEntries::add)
                forceRefreshKeys.add(key)
                val handle = handlesById[key.pluginId] ?: continue
                retryKeysByPage.getOrPut(key.pageIndex) { ArrayList() }.add(handle)
            }
        }
        dropCachedEntries(oldEntries)

        val retryPageIndices = retryKeysByPage.keys
        val pagesByIndex = pages.associateBy { it.index }
        val orderedIndices = retryPageIndices.sortedWith(
            compareBy<Int> { if (it in visibleIndices) 0 else 1 }.thenBy { it },
        )
        val work = orderedIndices.flatMap { pageIndex ->
            val page = pagesByIndex[pageIndex] ?: return@flatMap emptyList()
            retryKeysByPage[pageIndex].orEmpty().map { handle -> handle to page }
        }

        // Bump version so currently subscribed visible pageFlows immediately re-request with forceRefresh = true.
        version.update { it + 1 }

        if (work.isNotEmpty()) {
            chapterPrefetchJob?.cancel()
            activeChapterPrefetchId = null
            lateinit var launched: Job
            launched = scope.launch(ioDispatcher, start = CoroutineStart.LAZY) {
                try {
                    val total = work.size
                    val completed = AtomicInteger(0)
                    mutablePrefetchProgress.value = PrefetchProgress(0, total)
                    val concurrency = Semaphore(CHAPTER_PREFETCH_CONCURRENCY)
                    val startedJobs = ArrayList<Job>(work.size)
                    try {
                        coroutineScope {
                            work.map { (handle, page) ->
                                async {
                                    concurrency.withPermit {
                                        if (ensurePageStream(page)) {
                                            val ctx = contextFor(page)
                                            if (ctx != null) {
                                                val isVisible = page.index in visibleIndices
                                                val job = request(handle, page, ctx, visible = isVisible)
                                                if (job != null) {
                                                    synchronized(startedJobs) { startedJobs.add(job) }
                                                    job.join()
                                                }
                                            }
                                        }
                                        val done = completed.incrementAndGet()
                                        mutablePrefetchProgress.value = PrefetchProgress(done, total)
                                    }
                                }
                            }.awaitAll()
                        }
                    } catch (e: CancellationException) {
                        synchronized(startedJobs) { startedJobs.toList() }.forEach { it.cancel() }
                        throw e
                    }
                } finally {
                    if (currentCoroutineContext()[Job] === launched) {
                        mutablePrefetchProgress.value = null
                    }
                }
            }
            chapterPrefetchJob = launched
            launched.start()
        }

        return retryPageIndices.size
    }

    /** Cancels running jobs, recycles bitmaps and empties the cache. */
    fun clear() {
        chapterPrefetchJob?.cancel()
        chapterPrefetchJob = null
        activeChapterPrefetchId = null
        activeChapterId.value = null
        mutablePrefetchProgress.value = null
        val old = synchronized(lock) {
            val values = cache.values.toList()
            cache.clear()
            forceRefreshKeys.clear()
            pageFlows.clear()
            lastWindow = emptyList()
            values
        }
        dropCachedEntries(old)
        version.update { it + 1 }
    }

    /**
     * Drops every cached result of [pluginId] (e.g. after one of its toolbar toggles changed) and
     * re-runs the pages being viewed.
     */
    fun invalidatePlugin(pluginId: String) {
        chapterPrefetchJob?.cancel()
        chapterPrefetchJob = null
        activeChapterPrefetchId = null
        mutablePrefetchProgress.value = null
        val old = synchronized(lock) {
            forceRefreshKeys.removeAll { it.pluginId == pluginId }
            val keys = cache.keys.filter { it.pluginId == pluginId }
            keys.mapNotNull { cache.remove(it) }
        }
        dropCachedEntries(old)
        version.update { it + 1 }
    }

    /** Drops cached results for [pageIndex] in [chapterId] across all plugins and re-runs it. */
    fun invalidatePage(chapterId: Long, pageIndex: Int) {
        val old = synchronized(lock) {
            handles.value.forEach { forceRefreshKeys.add(OverlayPageKey(it.id, chapterId, pageIndex)) }
            val keys = cache.keys.filter { it.chapterId == chapterId && it.pageIndex == pageIndex }
            keys.mapNotNull { cache.remove(it) }
        }
        dropCachedEntries(old)
        version.update { it + 1 }
    }

    private fun dropCachedEntries(entries: List<Cached>) {
        entries.forEach { entry ->
            when (entry) {
                is Cached.Running -> entry.job.cancel()
                is Cached.Done -> entry.boxes.forEach {
                    it.mask?.recycle()
                    it.patch?.recycle()
                }
                is Cached.Failed -> Unit
            }
        }
    }

    private fun buildPageFlow(page: ReaderPage, context: () -> PageContext?): StateFlow<PageOverlayState> =
        combine(handles, visible, suppressedPlugins) { current, shown, suppressed ->
            Triple(current, shown, suppressed)
        }
            .flatMapLatest { (current, shown, suppressed) ->
                pageStates(page, context, current.filterNot { it.id in suppressed }, shown)
            }
            .distinctUntilChanged()
            .stateIn(scope, SharingStarted.WhileSubscribed(STOP_TIMEOUT_MS), PageOverlayState.Hidden)

    private fun pageStates(
        page: ReaderPage,
        context: () -> PageContext?,
        current: List<PluginHandle<ReaderOverlayPlugin>>,
        shown: Boolean,
    ): Flow<PageOverlayState> = flow {
        if (!shown || current.isEmpty()) {
            emit(PageOverlayState.Hidden)
            return@flow
        }
        if (page.stream == null) {
            emit(PageOverlayState.Processing)
            return@flow
        }
        val ctx = try {
            withContext(ioDispatcher) { context() }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            logcat(LogPriority.WARN, e) { "Failed to build page context" }
            null
        }
        if (ctx == null) {
            emit(PageOverlayState.Hidden)
            return@flow
        }
        emitAll(
            version.map {
                current.forEach { request(it, page, ctx, visible = true) }
                merged(current, ctx)
            },
        )
    }

    private fun merged(current: List<PluginHandle<ReaderOverlayPlugin>>, ctx: PageContext): PageOverlayState {
        val results = synchronized(lock) {
            current.map { cache[OverlayPageKey(it.id, ctx.chapterId, ctx.pageIndex)] }
        }
        val boxes = results.filterIsInstance<Cached.Done>().flatMap { it.boxes }
        val anyRunningOrMissing = results.any { it == null || it is Cached.Running }
        val anyNeedsRetry = results.any { it?.needsRetry == true }
        return when {
            boxes.isNotEmpty() -> PageOverlayState.Ready(boxes, partial = !anyRunningOrMissing && anyNeedsRetry)
            anyRunningOrMissing -> PageOverlayState.Processing
            results.any { it is Cached.Failed } ->
                PageOverlayState.Failed(results.filterIsInstance<Cached.Failed>().first().message)
            anyNeedsRetry -> PageOverlayState.Ready(emptyList(), partial = true)
            else -> PageOverlayState.Ready(emptyList())
        }
    }

    private fun request(
        handle: PluginHandle<ReaderOverlayPlugin>,
        page: ReaderPage,
        ctx: PageContext,
        visible: Boolean,
    ): Job? {
        val image = page.toPageImage() ?: return null
        val key = OverlayPageKey(handle.id, ctx.chapterId, ctx.pageIndex)
        val gate = synchronized(lock) { gates.getOrPut(handle.id) { Gate() } }
        val job: Job
        synchronized(lock) {
            val existing = cache[key]
            if (existing != null) return (existing as? Cached.Running)?.job // cached or in flight; the lookup also refreshes the LRU order
            val effectiveCtx = if (forceRefreshKeys.remove(key)) ctx.copy(forceRefresh = true) else ctx
            job = scope.launch(ioDispatcher, start = CoroutineStart.LAZY) {
                val result = try {
                    if (visible) gate.visibleActive.update { it + 1 } else gate.visibleActive.first { it == 0 }
                    val processed = try {
                        processWithCancelledRetry(gate, handle, effectiveCtx, image)
                    } finally {
                        if (visible) gate.visibleActive.update { it - 1 }
                    }
                    toDone(handle.id, key, effectiveCtx, processed)
                } catch (e: CancellationException) {
                    synchronized(lock) { if ((cache[key] as? Cached.Running)?.job === this.coroutineContext[Job]) cache.remove(key) }
                    throw e
                } catch (e: PluginException) {
                    logcat(LogPriority.WARN, e) { "Plugin ${handle.id} failed on page ${ctx.pageKey}" }
                    Cached.Failed(e.message ?: e::class.java.simpleName)
                } catch (e: Exception) {
                    logcat(LogPriority.ERROR, e) { "Plugin ${handle.id} failed on page ${ctx.pageKey}" }
                    Cached.Failed(e.message ?: e::class.java.simpleName)
                }
                store(key, result)
            }
            cache[key] = Cached.Running(job)
        }
        job.start()
        return job
    }

    private suspend fun processWithCancelledRetry(
        gate: Gate,
        handle: PluginHandle<ReaderOverlayPlugin>,
        ctx: PageContext,
        image: PageImage,
    ): OverlayResult {
        for (delayMs in CANCELLED_RETRY_DELAYS_MS) {
            try {
                return gate.permits.withPermit { handle.api.processPage(ctx, image) }
            } catch (e: PluginException.Remote) {
                if (e.code != PluginErrors.CANCELLED) throw e
                logcat(LogPriority.DEBUG) { "Plugin ${handle.id} cancelled page ${ctx.pageKey}; retrying in ${delayMs}ms" }
                delay(delayMs)
            }
        }
        return gate.permits.withPermit { handle.api.processPage(ctx, image) }
    }

    private fun toDone(pluginId: String, key: OverlayPageKey, ctx: PageContext, result: OverlayResult): Cached.Done {
        val payload = result.payload
        var bytes = 0L
        val boxes = result.boxes.map { box ->
            val mask = if (payload != null) box.mask?.let { decode(payload, it) } else null
            val patch = if (payload != null) box.patch?.let { decode(payload, it) } else null
            bytes += (mask?.allocationByteCount ?: 0) + (patch?.allocationByteCount ?: 0)
            RenderBox(pluginId, key, box, mask, patch)
        }
        return Cached.Done(ctx, boxes, bytes, partial = result.partial)
    }

    private fun store(key: OverlayPageKey, result: Cached) {
        synchronized(lock) {
            if (cache[key] !is Cached.Running) return // cleared meanwhile
            cache[key] = result
            trim()
        }
        version.update { it + 1 }
    }

    /** Drops the least recently used finished entries until within the limits. Call under [lock]. */
    private fun trim() {
        var bytes = cache.values.sumOf { (it as? Cached.Done)?.bytes ?: 0L }
        val iterator = cache.entries.iterator()
        while (iterator.hasNext() && (cache.size > maxEntries || bytes > maxBytes)) {
            val (_, entry) = iterator.next()
            if (entry is Cached.Running) continue
            if (entry is Cached.Done) bytes -= entry.bytes
            iterator.remove()
        }
    }

    private sealed interface Cached {
        class Running(val job: Job) : Cached

        data class Done(
            val context: PageContext,
            val boxes: List<RenderBox>,
            val bytes: Long,
            val partial: Boolean = false,
        ) : Cached

        data class Failed(val message: String) : Cached

        val needsRetry: Boolean
            get() = this is Failed || (this is Done && partial)
    }

    /** Per plugin: at most [PERMITS] concurrent calls, and prefetch waits while a visible page is queued. */
    private class Gate {
        val permits = Semaphore(PERMITS)
        val visibleActive = MutableStateFlow(0)
    }

    private companion object {
        const val MAX_ENTRIES = 48
        const val MAX_BYTES = 48L * 1024 * 1024
        const val PERMITS = 2
        const val CHAPTER_PREFETCH_CONCURRENCY = 2
        const val STOP_TIMEOUT_MS = 5_000L
        val CANCELLED_RETRY_DELAYS_MS = longArrayOf(50L, 150L, 300L)
    }
}

data class PrefetchProgress(val completed: Int, val total: Int)

/** Decodes the [ref] range of [payload] into a bitmap, or null when the range is invalid. */
fun decodeBlob(payload: ByteArray, ref: BlobRef): Bitmap? {
    if (ref.offset < 0 || ref.length <= 0 || ref.offset + ref.length > payload.size) return null
    return BitmapFactory.decodeByteArray(payload, ref.offset.toInt(), ref.length)
}
