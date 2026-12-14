package eu.kanade.presentation.more.settings.screen.plugins

import android.app.Application
import android.content.Intent
import androidx.core.net.toUri
import cafe.adriel.voyager.core.model.StateScreenModel
import cafe.adriel.voyager.core.model.screenModelScope
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import logcat.LogPriority
import rie_zel.komakit.plugin.host.ClearCacheResult
import rie_zel.komakit.plugin.host.PluginHost
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.update.PluginReleaseCheck
import rie_zel.komakit.plugin.update.PluginUpdate
import rie_zel.komakit.plugin.update.PluginUpdateChecker
import rie_zel.komakit.plugin.update.PluginUpdateFailure
import rie_zel.komakit.plugin.update.PluginUpdateInstaller
import rie_zel.komakit.plugin.update.PluginUpdateResult
import rie_zel.komakit.plugin.update.knownRelease
import tachiyomi.core.common.i18n.stringResource
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.core.common.util.lang.withUIContext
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
    private val releaseInfo = MutableStateFlow<Map<String, PluginReleaseCheck>>(emptyMap())
    private val available = ConcurrentHashMap<String, PluginUpdate>()

    init {
        combine(host.entries, updateStates, releaseInfo) { entries, updates, releases ->
            entries.map { entry ->
                val installedCode = (entry.origin as? PluginOrigin.External)?.versionCode
                val pending = available[entry.id]
                // The update is installed once the rescan reports its version.
                val update = if (pending != null && installedCode != null && installedCode >= pending.versionCode) {
                    null
                } else {
                    updates[entry.id]
                }
                val release = releases[entry.id]
                entry.toRowUi().copy(
                    update = update,
                    changelog = release?.changelog,
                    changelogVersion = release?.latestVersion,
                    releaseLink = release?.releaseLink,
                )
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
                val current = updateStates.value[entry.id]
                if (current is PluginUpdateUi.Downloading || current is PluginUpdateUi.Checking) return@forEach
                setUpdate(entry.id, PluginUpdateUi.Checking)
                launchIO {
                    val result = try {
                        checker.checkRelease(entry)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        logcat(LogPriority.WARN, e) { "Update check failed for ${entry.id}" }
                        null
                    }
                    if (result != null) {
                        releaseInfo.update { it + (entry.id to result) }
                    }
                    val found = result?.update
                    if (found != null) available[entry.id] = found else available.remove(entry.id)
                    setUpdate(entry.id, found?.let { PluginUpdateUi.Available(it.version) })
                }
            }
        }
    }

    /** Downloads, verifies and opens the system installer for the update found for plugin [id]. */
    fun installUpdate(id: String) {
        val update = available[id] ?: return
        val installed = host.entries.value.firstOrNull { it.id == id }?.origin ?: return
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

    fun showChangelog(row: PluginRowUi) {
        mutableState.update { it.copy(dialog = PluginsDialog.Changelog(row)) }
    }

    fun confirmRevoke(id: String) {
        host.revokeTrust(id)
        dismissDialog()
    }

    fun dismissDialog() {
        mutableState.update { it.copy(dialog = null) }
    }

    fun refresh() {
        screenModelScope.launchIO {
            host.rescan()
            checkUpdates()
        }
    }

    fun clearCache(id: String) {
        screenModelScope.launchIO {
            val message = when (host.clearPluginCache(id)) {
                ClearCacheResult.Cleared -> KMR.strings.plugin_cache_cleared
                ClearCacheResult.NotSupported -> KMR.strings.plugin_cache_not_supported
                ClearCacheResult.Unavailable, ClearCacheResult.Failed -> KMR.strings.plugin_cache_clear_failed
            }
            withUIContext { context.toast(message) }
        }
    }

    fun requestClearCaches() {
        val active = state.value.plugins.filter { it.isActive }
        when {
            active.isEmpty() -> Unit
            active.size == 1 -> clearCache(active.single().id)
            else -> mutableState.update {
                it.copy(dialog = PluginsDialog.ClearCaches(plugins = active.toImmutableList()))
            }
        }
    }

    fun clearSelectedCaches(ids: Set<String>) {
        dismissDialog()
        if (ids.isEmpty()) return
        if (ids.size == 1) {
            clearCache(ids.single())
            return
        }
        screenModelScope.launchIO {
            val cleared = ids.count { host.clearPluginCache(it) == ClearCacheResult.Cleared }
            val message = when (cleared) {
                0 -> context.stringResource(KMR.strings.plugin_caches_none_cleared)
                1 -> context.stringResource(KMR.strings.plugin_cache_cleared)
                else -> context.stringResource(KMR.strings.plugin_caches_cleared, cleared)
            }
            withUIContext { context.toast(message) }
        }
    }

    fun uninstall(packageName: String) {
        val intent = Intent(Intent.ACTION_DELETE, "package:$packageName".toUri())
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
    }
}
