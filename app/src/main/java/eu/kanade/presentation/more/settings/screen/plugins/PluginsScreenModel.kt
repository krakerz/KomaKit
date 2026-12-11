package eu.kanade.presentation.more.settings.screen.plugins

import cafe.adriel.voyager.core.model.StateScreenModel
import cafe.adriel.voyager.core.model.screenModelScope
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import rie_zel.komakit.plugin.host.PluginHost
import tachiyomi.core.common.util.lang.launchIO
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

class PluginsScreenModel(
    private val host: PluginHost = Injekt.get(),
) : StateScreenModel<PluginsScreenState>(PluginsScreenState()) {

    init {
        host.entries
            .onEach { entries ->
                val rows = entries.map { it.toRowUi() }.toImmutableList()
                mutableState.update { it.copy(loading = false, plugins = rows) }
            }
            .launchIn(screenModelScope)
    }

    fun onToggle(id: String, enabled: Boolean) {
        val row = state.value.plugins.firstOrNull { it.id == id } ?: return
        when (enableAction(row, enabled)) {
            EnableAction.ENABLE -> host.setEnabled(id, true)
            EnableAction.DISABLE -> host.setEnabled(id, false)
            EnableAction.ASK_TRUST -> mutableState.update { it.copy(dialog = PluginsDialog.Trust(row)) }
            EnableAction.BLOCKED -> Unit
        }
    }

    fun confirmTrust(id: String) {
        host.trust(id)
        host.setEnabled(id, true)
        dismissDialog()
    }

    fun askRevoke(row: PluginRowUi) {
        mutableState.update { it.copy(dialog = PluginsDialog.RevokeTrust(row)) }
    }

    fun confirmRevoke(id: String) {
        host.revokeTrust(id)
        dismissDialog()
    }

    fun dismissDialog() {
        mutableState.update { it.copy(dialog = null) }
    }

    fun refresh() {
        screenModelScope.launchIO { host.rescan() }
    }
}
