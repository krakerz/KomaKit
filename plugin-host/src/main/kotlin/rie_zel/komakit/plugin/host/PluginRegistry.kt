package rie_zel.komakit.plugin.host

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import logcat.LogPriority
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.host.external.ExternalCandidate
import rie_zel.komakit.plugin.host.external.PluginPackageScanner
import tachiyomi.core.common.util.system.logcat

sealed interface PluginChange {
    val id: String

    data class Added(override val id: String) : PluginChange

    data class Removed(override val id: String) : PluginChange

    data class Updated(override val id: String) : PluginChange
}

/** Merges bundled plugins, the last package scan and the persisted state into [entries]. */
class PluginRegistry(
    private val scanner: PluginPackageScanner,
    private val stateStore: PluginStateStore,
    scope: CoroutineScope,
    private val ioDispatcher: CoroutineDispatcher,
) {
    private val bundled = MutableStateFlow<Map<String, BundledPlugin>>(emptyMap())
    private val candidates = MutableStateFlow<List<ExternalCandidate>>(emptyList())
    private val crashed = MutableStateFlow<Set<String>>(emptySet())
    private val scanLock = Mutex()
    private val mutableChanges = MutableSharedFlow<PluginChange>(extraBufferCapacity = 64)

    private val persisted = combine(stateStore.enabledIds, stateStore.disabledIds, stateStore.trustedKeys) { enabled, disabled, trusted ->
        PersistedState(enabled, disabled, trusted)
    }

    val entries: StateFlow<List<PluginEntry>> = combine(bundled, candidates, crashed, persisted) { bundledPlugins, scanned, crashedIds, state ->
        val externalEntries = scanned.map { it.toEntry(state, crashedIds) }
        val shadowedIds = externalEntries
            .filter { it.trust == TrustState.TRUSTED && it.status == PluginStatus.Ready }
            .mapTo(HashSet()) { it.id }
        val bundledEntries = bundledPlugins.values
            .filterNot { it.descriptor.id in shadowedIds }
            .map { it.toEntry(state) }
        bundledEntries.sortedBy { it.descriptor.name.lowercase() } +
            externalEntries.sortedBy { it.descriptor.name.lowercase() }
    }.stateIn(scope, SharingStarted.Eagerly, emptyList())

    /** Diffs of consecutive scans, so stale bindings can be dropped. */
    val changes: SharedFlow<PluginChange> = mutableChanges.asSharedFlow()

    fun registerBundled(plugin: BundledPlugin) {
        val id = plugin.descriptor.id
        var added = false
        bundled.update { current ->
            if (id in current) {
                current
            } else {
                added = true
                current + (id to plugin)
            }
        }
        if (!added) logcat(LogPriority.WARN) { "Ignoring duplicate bundled plugin $id" }
    }

    fun bundledPlugin(id: String): BundledPlugin? = bundled.value[id]

    fun isBundledActive(id: String): Boolean {
        val plugin = bundled.value[id] ?: return false
        val state = PersistedState(
            enabled = stateStore.enabledIds.value,
            disabled = stateStore.disabledIds.value,
            trusted = stateStore.trustedKeys.value,
        )
        if (!isEnabled(plugin.descriptor, state)) return false
        val crashedIds = crashed.value
        val isShadowed = candidates.value.any { candidate ->
            candidate.packageName == id &&
                candidate.toEntry(state, crashedIds).let {
                    it.trust == TrustState.TRUSTED && it.status == PluginStatus.Ready
                }
        }
        return !isShadowed
    }

    fun entry(id: String): PluginEntry? = entries.value.firstOrNull { it.id == id }

    suspend fun rescan() = scanLock.withLock {
        val result = withContext(ioDispatcher) { scanner.scan() }
        val previous = candidates.value.associateBy { it.packageName }
        val current = result.associateBy { it.packageName }
        candidates.value = result

        val removed = previous.keys - current.keys
        crashed.update { it - removed }
        removed.forEach { mutableChanges.emit(PluginChange.Removed(it)) }
        current.forEach { (id, candidate) ->
            val old = previous[id]
            when {
                old == null -> mutableChanges.emit(PluginChange.Added(id))
                old != candidate -> mutableChanges.emit(PluginChange.Updated(id))
            }
        }
    }

    fun setEnabled(id: String, enabled: Boolean) = stateStore.setEnabled(id, enabled)

    /** Trusts the signing certificate the plugin currently has. */
    fun trust(id: String) {
        val origin = entry(id)?.origin as? PluginOrigin.External ?: return
        val sha = origin.signatureSha256 ?: return
        stateStore.trust(origin.packageName, sha)
    }

    fun revokeTrust(id: String) = stateStore.revokeTrust(id)

    /** Marks a plugin as failed for this session (crash loop); a rescan after removal clears it. */
    fun markCrashed(id: String) = crashed.update { it + id }

    private fun BundledPlugin.toEntry(state: PersistedState) = PluginEntry(
        descriptor = descriptor,
        origin = PluginOrigin.Bundled,
        enabled = isEnabled(descriptor, state),
        trust = TrustState.NOT_REQUIRED,
        status = PluginStatus.Ready,
    )

    private fun ExternalCandidate.toEntry(state: PersistedState, crashedIds: Set<String>): PluginEntry {
        val descriptor = PluginDescriptor(
            id = packageName,
            name = label,
            version = versionName,
            description = description,
            apiVersion = apiVersion ?: 0,
            capabilities = capabilities,
            contentTypes = contentTypes,
            enabledByDefault = false,
        )
        val trusted = signatureSha256 != null && "$packageName:$signatureSha256" in state.trusted
        val status = when {
            !exported -> PluginStatus.Incompatible("Service is not exported")
            apiVersion == null -> PluginStatus.Incompatible("Missing API version")
            apiVersion !in PluginContract.MIN_SUPPORTED_API_VERSION..PluginContract.API_VERSION ->
                PluginStatus.Incompatible(
                    "API version $apiVersion not supported " +
                        "(${PluginContract.MIN_SUPPORTED_API_VERSION}..${PluginContract.API_VERSION})",
                )
            signatureSha256 == null -> PluginStatus.Error("unsigned")
            packageName in crashedIds -> PluginStatus.Error("crashed")
            else -> PluginStatus.Ready
        }
        return PluginEntry(
            descriptor = descriptor,
            origin = PluginOrigin.External(packageName, serviceClass, versionCode, signatureSha256),
            enabled = isEnabled(descriptor, state),
            trust = if (trusted) TrustState.TRUSTED else TrustState.UNTRUSTED,
            status = status,
        )
    }

    private fun isEnabled(descriptor: PluginDescriptor, state: PersistedState): Boolean =
        descriptor.id in state.enabled || (descriptor.id !in state.disabled && descriptor.enabledByDefault)

    private data class PersistedState(
        val enabled: Set<String>,
        val disabled: Set<String>,
        val trusted: Set<String>,
    )
}
