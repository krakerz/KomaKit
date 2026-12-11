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
) {
    private val contentType = MutableStateFlow(ContentType.MANGA)

    private val handles: StateFlow<List<PluginHandle<ReaderActionPlugin>>> = contentType
        .flatMapLatest { handlesFor(it) }
        .stateIn(scope, SharingStarted.Eagerly, emptyList())

    // Toggle state the user changed, kept across reloads by (pluginId, actionId).
    private val toggled = MutableStateFlow<Map<Pair<String, String>, Boolean>>(emptyMap())

    private val loaded = MutableStateFlow<List<ReaderPluginActionUi>>(emptyList())

    val actions: StateFlow<ImmutableList<ReaderPluginActionUi>> = combine(loaded, toggled) { list, state ->
        list.map { ui -> ui.copy(checked = state[ui.pluginId to ui.action.id] ?: ui.checked) }.toImmutableList()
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
            }.collect { loaded.value = it }
        }
    }

    fun setContentType(type: ContentType) {
        contentType.value = type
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
        if (state != null) toggled.update { it + ((pluginId to actionId) to state) }
        scope.launch {
            try {
                handle.api.onAction(actionId, state, session)
                onPluginActionHandled(pluginId)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                logcat(LogPriority.WARN, e) { "Plugin $pluginId action $actionId failed" }
            }
        }
    }
}
