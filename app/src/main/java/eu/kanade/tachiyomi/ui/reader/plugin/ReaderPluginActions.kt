package eu.kanade.tachiyomi.ui.reader.plugin

import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import logcat.LogPriority
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.ReaderActionKind
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.host.PluginHandle
import tachiyomi.core.common.util.system.logcat

/** The plugin buttons and toggles of the reader's bottom bar, and their dispatch. */
@OptIn(ExperimentalCoroutinesApi::class)
class ReaderPluginActions(
    handlesFor: (ContentType) -> Flow<List<PluginHandle<ReaderActionPlugin>>>,
    private val scope: CoroutineScope,
    private val onPluginActionHandled: (String) -> Unit = {},
    private val onToggleChanged: (pluginId: String, enabled: Boolean) -> Unit = { _, _ -> },
) {
    private val contentType = MutableStateFlow(ContentType.MANGA)

    private val handles: StateFlow<List<PluginHandle<ReaderActionPlugin>>> = contentType
        .flatMapLatest { handlesFor(it) }
        .stateIn(scope, SharingStarted.Eagerly, emptyList())

    // Toggle state the user changed, kept across reloads by (pluginId, actionId).
    private val toggled = MutableStateFlow<Map<Pair<String, String>, Boolean>>(emptyMap())

    // Category auto-enable decisions per pluginId; applied to TOGGLE actions not manually flipped.
    private val autoEnableDecisions = MutableStateFlow<Map<String, Boolean>>(emptyMap())

    // Plugins for which applyAutoEnable(id, true) already dispatched onAction(actionId, true, session).
    private val pendingLock = Any()
    private val autoEnableOnSent = HashSet<String>()
    private val pendingAutoEnableSessions = HashMap<String, () -> SessionContext?>()

    private val loaded = MutableStateFlow<List<ReaderPluginActionUi>>(emptyList())

    val actions: StateFlow<ImmutableList<ReaderPluginActionUi>> = combine(
        loaded,
        toggled,
        autoEnableDecisions,
    ) { list, state, autoDecisions ->
        list.map { ui ->
            val key = ui.pluginId to ui.action.id
            val effectiveChecked = when {
                ui.action.kind != ReaderActionKind.TOGGLE -> ui.checked
                key in state -> state.getValue(key)
                ui.pluginId in autoDecisions -> autoDecisions.getValue(ui.pluginId)
                else -> ui.checked
            }
            ui.copy(checked = effectiveChecked)
        }.toImmutableList()
    }.stateIn(scope, SharingStarted.Eagerly, persistentListOf())

    init {
        scope.launch {
            combine(handles, contentType) { current, type -> current to type }.mapLatest { (current, type) ->
                current.flatMap { handle ->
                    try {
                        handle.api.actions(type).map { ReaderPluginActionUi(handle.id, it, it.initialState) }
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        logcat(LogPriority.WARN, e) { "Plugin ${handle.id} actions failed" }
                        emptyList()
                    }
                }
            }.collect { items ->
                loaded.value = items
                dispatchPendingAutoEnableOn()
            }
        }
    }

    fun setContentType(type: ContentType) {
        contentType.value = type
    }

    /**
     * Applies the category auto-enable decision for [pluginId] without overwriting toggles the
     * user already flipped manually. When [enabled] is true and a toggle loaded with
     * `initialState == false`, dispatches `onAction(actionId, true, session)` once when a session
     * is available.
     */
    fun applyAutoEnable(pluginId: String, enabled: Boolean, session: () -> SessionContext?) {
        autoEnableDecisions.update { it + (pluginId to enabled) }
        if (enabled) {
            synchronized(pendingLock) {
                pendingAutoEnableSessions[pluginId] = session
            }
            dispatchPendingAutoEnableOn()
        } else {
            synchronized(pendingLock) {
                pendingAutoEnableSessions.remove(pluginId)
            }
        }
    }

    private fun dispatchPendingAutoEnableOn() {
        val currentLoaded = loaded.value
        val currentHandles = handles.value
        val manual = toggled.value
        val toDispatch = mutableListOf<Triple<PluginHandle<ReaderActionPlugin>, SessionContext, List<ReaderPluginActionUi>>>()
        synchronized(pendingLock) {
            val iterator = pendingAutoEnableSessions.entries.iterator()
            while (iterator.hasNext()) {
                val (pluginId, sessionProvider) = iterator.next()
                if (pluginId in autoEnableOnSent) {
                    iterator.remove()
                    continue
                }
                val pluginActions = currentLoaded.filter {
                    it.pluginId == pluginId && it.action.kind == ReaderActionKind.TOGGLE
                }
                if (pluginActions.isEmpty()) continue
                val handle = currentHandles.firstOrNull { it.id == pluginId } ?: continue
                val toEnable = pluginActions.filter {
                    !it.action.initialState && (pluginId to it.action.id) !in manual
                }
                if (toEnable.isEmpty()) {
                    autoEnableOnSent.add(pluginId)
                    iterator.remove()
                    continue
                }
                val session = sessionProvider() ?: continue
                autoEnableOnSent.add(pluginId)
                iterator.remove()
                toDispatch.add(Triple(handle, session, toEnable))
            }
        }
        for ((handle, session, toEnable) in toDispatch) {
            scope.launch {
                try {
                    for (ui in toEnable) {
                        handle.api.onAction(ui.action.id, true, session)
                    }
                    onPluginActionHandled(handle.id)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    logcat(LogPriority.WARN, e) { "Plugin ${handle.id} auto-enable failed" }
                }
            }
        }
    }

    /** Toggles flip their state and pass it on; buttons pass null. Does nothing without a [session]. */
    fun onAction(pluginId: String, actionId: String, session: SessionContext?) {
        if (session == null) return
        val handle = handles.value.firstOrNull { it.id == pluginId } ?: return
        val ui = actions.value.firstOrNull { it.pluginId == pluginId && it.action.id == actionId } ?: return
        val state = when (ui.action.kind) {
            ReaderActionKind.TOGGLE -> !ui.checked
            ReaderActionKind.BUTTON -> null
        }
        if (state != null) {
            toggled.update { it + ((pluginId to actionId) to state) }
            if (!state) {
                onToggleChanged(pluginId, false)
            }
        }
        scope.launch {
            try {
                handle.api.onAction(actionId, state, session)
                if (state == true) {
                    onToggleChanged(pluginId, true)
                }
                onPluginActionHandled(pluginId)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                logcat(LogPriority.WARN, e) { "Plugin $pluginId action $actionId failed" }
            }
        }
    }
}
