package rie_zel.komakit.plugin.host

import android.app.Application
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import logcat.LogPriority
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.capability.ReadingSessionHook
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.api.capability.TranslationProvider
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.ipc.PluginMethods
import rie_zel.komakit.plugin.api.ipc.PluginTransport
import rie_zel.komakit.plugin.api.ipc.WireResult
import rie_zel.komakit.plugin.api.ipc.remoteCapabilities
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.api.model.ReadingSessionEvent
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import rie_zel.komakit.plugin.host.external.AndroidPluginPackageScanner
import rie_zel.komakit.plugin.host.external.PluginConnectionManager
import rie_zel.komakit.plugin.host.external.PluginPackageReceiver
import tachiyomi.core.common.preference.Preference
import tachiyomi.core.common.preference.PreferenceStore
import tachiyomi.core.common.util.system.logcat
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The facade the reader and settings screens use: discovers bundled and external plugins, tracks
 * enable/trust state and hands out per-capability handles.
 *
 * Flows never throw. Calls on a handle's `api` may throw [PluginException]; callers must catch it.
 */
class PluginHost(private val context: Application, preferenceStore: PreferenceStore) {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val preferences = PluginPreferences(preferenceStore)
    private val registry = PluginRegistry(
        scanner = AndroidPluginPackageScanner(context),
        stateStore = PreferencePluginStateStore(preferences, scope),
        scope = scope,
        ioDispatcher = Dispatchers.IO,
    )
    private val connections = PluginConnectionManager(
        context = context,
        scope = scope,
        onCrashLoop = registry::markCrashed,
        onConnected = ::onConnected,
    )
    private val receiver = PluginPackageReceiver(::onPackageChanged)
    private val started = AtomicBoolean(false)
    private val rescanRequests = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    private val externalCapabilities = ConcurrentHashMap<String, Pair<PluginOrigin, PluginCapabilities>>()
    private val sessionQueues = ConcurrentHashMap<String, Channel<suspend () -> Unit>>()

    val entries: StateFlow<List<PluginEntry>> = registry.entries

    /** Idempotent: registers the package receiver and runs the first scan. */
    @OptIn(FlowPreview::class)
    fun start() {
        if (!started.compareAndSet(false, true)) return
        receiver.register(context)
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            registry.changes.collect { change ->
                externalCapabilities.remove(change.id)
                connections.disconnect(change.id)
            }
        }
        scope.launch {
            rescanRequests.debounce(RESCAN_DEBOUNCE_MS).collect { rescanSafely() }
        }
        scope.launch { trackLifecycle() }
        scope.launch { rescanSafely() }
    }

    fun registerBundled(plugin: BundledPlugin) = registry.registerBundled(plugin)

    fun isBundledActive(id: String): Boolean = registry.isBundledActive(id)

    fun setEnabled(id: String, enabled: Boolean) = registry.setEnabled(id, enabled)

    fun trust(id: String) = registry.trust(id)

    fun revokeTrust(id: String) {
        registry.revokeTrust(id)
        connections.disconnect(id)
    }

    suspend fun rescan() = registry.rescan()

    suspend fun clearPluginCache(id: String): ClearCacheResult {
        val entry = registry.entry(id)?.takeIf { it.isActive } ?: return ClearCacheResult.Unavailable
        return clearPluginCache(
            entry = entry,
            bundledPlugin = { registry.bundledPlugin(entry.id)?.instance },
            transportFor = { connections.transport(it) },
        )
    }

    suspend fun clearAllPluginCaches(): Int {
        var cleared = 0
        for (entry in entries.value) {
            if (!entry.isActive) continue
            if (clearPluginCache(entry.id) == ClearCacheResult.Cleared) {
                cleared++
            }
        }
        return cleared
    }

    fun overlayPlugins(contentType: ContentType): Flow<List<PluginHandle<ReaderOverlayPlugin>>> =
        handles(Capability.READER_OVERLAY, contentType) { it.readerOverlay }

    fun actionPlugins(contentType: ContentType): Flow<List<PluginHandle<ReaderActionPlugin>>> =
        handles(Capability.READER_ACTION, contentType) { it.readerAction }

    fun translationProviders(contentType: ContentType): Flow<List<PluginHandle<TranslationProvider>>> =
        handles(Capability.TRANSLATION, contentType) { it.translation }

    fun trackerPlugins(contentType: ContentType = ContentType.MANGA): Flow<List<PluginHandle<TrackerPlugin>>> =
        handles(Capability.TRACKER, contentType) { it.tracker }

    /** Fans the event out to the active session hooks, in order per plugin; errors are only logged. */
    fun dispatchSessionEvent(event: ReadingSessionEvent) {
        val hooks = selectHandles<ReadingSessionHook>(
            entries.value,
            Capability.READING_SESSION,
            event.session.contentType,
            { it.readingSession },
            ::capabilitiesOf,
        )
        for (hook in hooks) {
            val queue = sessionQueues.getOrPut(hook.id) { newSessionQueue(hook.id) }
            queue.trySend { hook.api.onSessionEvent(event) }
        }
    }

    suspend fun settingsSchema(id: String): SettingsSchema? {
        val entry = registry.entry(id)?.takeIf { it.isActive } ?: return null
        val settings = capabilitiesOf(entry)?.settings ?: return null
        return guarded(id, "settingsSchema") { settings.settingsSchema() }
    }

    fun settingValue(id: String, item: SettingItem): Preference<SettingValue> = preferences.setting(id, item)

    fun autoEnableCategories(id: String): Preference<Set<String>> = preferences.autoEnableCategories(id)

    /** Persists the value and pushes every value of the plugin to it. */
    suspend fun updateSetting(id: String, key: String, value: SettingValue) {
        val schema = settingsSchema(id) ?: return
        val item = schema.items.firstOrNull { it.key == key && it !is SettingItem.Header } ?: return
        settingValue(id, item).set(value)
        val entry = registry.entry(id) ?: return
        val settings = capabilitiesOf(entry)?.settings ?: return
        guarded(id, "onSettingsChanged") { settings.onSettingsChanged(settingValues(id, schema)) }
    }

    private fun settingValues(id: String, schema: SettingsSchema): Map<String, SettingValue> =
        schema.items
            .filter { it !is SettingItem.Header }
            .associate { it.key to settingValue(id, it).get() }

    private fun <T : Any> handles(
        capability: Capability,
        contentType: ContentType,
        slot: (PluginCapabilities) -> T?,
    ): Flow<List<PluginHandle<T>>> = entries
        .map { selectHandles(it, capability, contentType, slot, ::capabilitiesOf) }
        .distinctUntilChanged()

    /** Bundled plugins resolve to their instance, external ones to proxies over a lazily bound transport. */
    private fun capabilitiesOf(entry: PluginEntry): PluginCapabilities? = try {
        when (val origin = entry.origin) {
            PluginOrigin.Bundled -> registry.bundledPlugin(entry.id)?.instance?.capabilities
            is PluginOrigin.External -> {
                val cached = externalCapabilities[entry.id]
                if (cached != null && cached.first == origin) {
                    cached.second
                } else {
                    val resolved = remoteCapabilities(LazyTransport(entry.id), entry.descriptor.capabilities)
                    externalCapabilities[entry.id] = origin to resolved
                    resolved
                }
            }
        }
    } catch (e: Exception) {
        logcat(LogPriority.ERROR, e) { "Cannot resolve plugin ${entry.id}" }
        null
    }

    /** Resolves the entry and binds on each call, so it survives plugin deaths and reconnects. */
    private inner class LazyTransport(private val id: String) : PluginTransport {
        override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
            val entry = registry.entry(id)?.takeIf { it.isActive }
                ?: throw PluginException.Incompatible("Plugin $id is not active")
            return connections.transport(entry).call(method, argsJson, input)
        }
    }

    private suspend inline fun <R> guarded(id: String, what: String, block: () -> R): R? = try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        logcat(LogPriority.WARN, e) { "Plugin $id: $what failed" }
        null
    }

    private fun newSessionQueue(id: String): Channel<suspend () -> Unit> {
        val queue = Channel<suspend () -> Unit>(SESSION_QUEUE_SIZE, BufferOverflow.DROP_OLDEST)
        scope.launch {
            for (job in queue) {
                guarded(id, "session event") { job() }
            }
        }
        return queue
    }

    private suspend fun onConnected(entry: PluginEntry, transport: PluginTransport) {
        transport.call(PluginMethods.ON_ENABLE, PluginMethods.EMPTY_JSON)
        if (Capability.SETTINGS in entry.descriptor.capabilities) {
            val settings = remoteCapabilities(transport, setOf(Capability.SETTINGS)).settings ?: return
            settings.onSettingsChanged(settingValues(entry.id, settings.settingsSchema()))
        }
    }

    /** Bundled plugins get onEnable/onDisable on activation changes; external ones on connect/disable. */
    private suspend fun trackLifecycle() {
        var previous = emptyMap<String, PluginEntry>()
        registry.entries.collect { list ->
            val current = list.associateBy { it.id }
            for ((id, entry) in current) {
                if (entry.isActive && previous[id]?.isActive != true && entry.origin is PluginOrigin.Bundled) {
                    scope.launch {
                        val instance = registry.bundledPlugin(id)?.instance ?: return@launch
                        guarded(id, "onEnable") { instance.onEnable() }
                        if (Capability.SETTINGS in entry.descriptor.capabilities) {
                            val settings = instance.capabilities.settings ?: return@launch
                            guarded(id, "onSettingsChanged") {
                                settings.onSettingsChanged(settingValues(id, settings.settingsSchema()))
                            }
                        }
                    }
                }
            }
            for ((id, old) in previous) {
                if (!old.isActive || current[id]?.isActive == true) continue
                scope.launch { onDeactivated(old) }
            }
            previous = current
        }
    }

    private suspend fun onDeactivated(entry: PluginEntry) {
        when (entry.origin) {
            PluginOrigin.Bundled -> registry.bundledPlugin(entry.id)?.takeIf { it.isCreated }?.let {
                guarded(entry.id, "onDisable") { it.instance.onDisable() }
            }
            is PluginOrigin.External -> {
                connections.connectedTransport(entry.id)?.let { transport ->
                    guarded(entry.id, "onDisable") { transport.call(PluginMethods.ON_DISABLE, PluginMethods.EMPTY_JSON) }
                }
                connections.disconnect(entry.id)
            }
        }
    }

    private fun onPackageChanged(packageName: String) {
        connections.disconnect(packageName)
        rescanRequests.tryEmit(Unit)
    }

    private suspend fun rescanSafely() {
        try {
            registry.rescan()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            logcat(LogPriority.ERROR, e) { "Plugin scan failed" }
        }
    }

    private companion object {
        const val RESCAN_DEBOUNCE_MS = 500L
        const val SESSION_QUEUE_SIZE = 64
    }
}

sealed interface ClearCacheResult {
    data object Cleared : ClearCacheResult

    data object NotSupported : ClearCacheResult

    data object Unavailable : ClearCacheResult

    data object Failed : ClearCacheResult
}

internal suspend fun clearPluginCache(
    entry: PluginEntry,
    bundledPlugin: () -> KomaKitPlugin?,
    transportFor: suspend (PluginEntry) -> PluginTransport,
): ClearCacheResult {
    if (!entry.isActive) return ClearCacheResult.Unavailable
    return try {
        when (entry.origin) {
            PluginOrigin.Bundled -> {
                val instance = bundledPlugin() ?: return ClearCacheResult.Unavailable
                instance.clearCache()
            }
            is PluginOrigin.External -> {
                transportFor(entry).call(PluginMethods.CLEAR_CACHE, PluginMethods.EMPTY_JSON)
            }
        }
        ClearCacheResult.Cleared
    } catch (e: CancellationException) {
        throw e
    } catch (e: PluginException.NotSupported) {
        logcat.logcat("PluginHost", LogPriority.INFO) { "Plugin ${entry.id} does not support clearCache" }
        ClearCacheResult.NotSupported
    } catch (e: PluginException.Remote) {
        if (e.code == PluginErrors.NOT_SUPPORTED) {
            logcat.logcat("PluginHost", LogPriority.INFO) { "Plugin ${entry.id} does not support clearCache" }
            ClearCacheResult.NotSupported
        } else {
            logcat.logcat("PluginHost", LogPriority.WARN) { "Plugin ${entry.id}: clearCache failed: ${e.message}" }
            ClearCacheResult.Failed
        }
    } catch (e: Exception) {
        logcat.logcat("PluginHost", LogPriority.WARN) { "Plugin ${entry.id}: clearCache failed: ${e.message}" }
        ClearCacheResult.Failed
    }
}
