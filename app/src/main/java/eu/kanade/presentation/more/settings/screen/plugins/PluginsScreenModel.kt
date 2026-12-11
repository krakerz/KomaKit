package eu.kanade.presentation.more.settings.screen.plugins

import android.app.Application
import cafe.adriel.voyager.core.model.StateScreenModel
import cafe.adriel.voyager.core.model.screenModelScope
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import logcat.LogPriority
import rie_zel.komakit.plugin.host.PluginHost
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.update.PluginUpdate
import rie_zel.komakit.plugin.update.PluginUpdateChecker
import rie_zel.komakit.plugin.update.PluginUpdateFailure
import rie_zel.komakit.plugin.update.PluginUpdateInstaller
import rie_zel.komakit.plugin.update.PluginUpdateResult
import rie_zel.komakit.plugin.update.knownRelease
import tachiyomi.core.common.i18n.stringResource
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.core.common.util.system.logcat
import tachiyomi.i18n.kmk.KMR
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.util.concurrent.ConcurrentHashMap

class PluginsScreenModel(
    private val host: PluginHost = Injekt.get(),
    private val checker: PluginUpdateChecker = Injekt.get(),
    private val installer: PluginUpdateInstaller = Injekt.get(),
    private val context: Application = Injekt.get(),
) : StateScreenModel<PluginsScreenState>(PluginsScreenState()) {

    // By plugin id. [updateStates] drives the rows; [available] keeps what [installUpdate] needs.
    private val updateStates = MutableStateFlow<Map<String, PluginUpdateUi>>(emptyMap())
    private val available = ConcurrentHashMap<String, PluginUpdate>()

    init {
        combine(host.entries, updateStates) { entries, updates ->
            entries.map { entry ->
                val installedCode = (entry.origin as? PluginOrigin.External)?.versionCode
                val pending = available[entry.id]
                // The update is installed once the rescan reports its version.
                val update = if (pending != null && installedCode != null && installedCode >= pending.versionCode) {
                    null
                } else {
                    updates[entry.id]
                }
                entry.toRowUi().copy(update = update)
            }.toImmutableList()
        }
            .onEach { rows -> mutableState.update { it.copy(loading = false, plugins = rows) } }
            .launchIn(screenModelScope)
        checkUpdates()
    }

    /** Looks up newer releases of the known external plugins once; offline or API errors leave the row as is. */
    private fun checkUpdates() {
        screenModelScope.launchIO {
            val candidates = host.entries.first().filter { knownRelease(it) != null }
            candidates.forEach { entry ->
                setUpdate(entry.id, PluginUpdateUi.Checking)
                launchIO {
                    val found = try {
                        checker.check(entry)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        logcat(LogPriority.WARN, e) { "Update check failed for ${entry.id}" }
                        null
                    }
                    if (found != null) available[entry.id] = found
                    setUpdate(entry.id, found?.let { PluginUpdateUi.Available(it.version) })
                }
            }
        }
    }

    /** Downloads, verifies and opens the system installer for the update found for plugin [id]. */
    fun installUpdate(id: String) {
        val update = available[id] ?: return
        val installed = host.entries.value.firstOrNull { it.id == id }?.origin as? PluginOrigin.External ?: return
        if (updateStates.value[id] is PluginUpdateUi.Downloading) return
        setUpdate(id, PluginUpdateUi.Downloading(0f))
        screenModelScope.launchIO {
            val result = try {
                installer.install(update, installed) { setUpdate(id, PluginUpdateUi.Downloading(it)) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                logcat(LogPriority.WARN, e) { "Plugin update failed for $id" }
                PluginUpdateResult.Failed(PluginUpdateFailure.Download(e.message.orEmpty()))
            }
            setUpdate(
                id,
                when (result) {
                    // Back to the button, so a cancelled system prompt can be retried.
                    PluginUpdateResult.InstallPrompted -> PluginUpdateUi.Available(update.version)
                    is PluginUpdateResult.Failed -> PluginUpdateUi.Failed(result.failure.message())
                },
            )
        }
    }

    private fun setUpdate(id: String, state: PluginUpdateUi?) {
        updateStates.update { if (state == null) it - id else it + (id to state) }
    }

    private fun PluginUpdateFailure.message(): String = when (this) {
        is PluginUpdateFailure.Download -> context.stringResource(KMR.strings.plugin_update_failed, message)
        PluginUpdateFailure.Rejected -> context.stringResource(KMR.strings.plugin_update_rejected)
        PluginUpdateFailure.SignatureMismatch -> context.stringResource(KMR.strings.plugin_update_bad_signature)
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
