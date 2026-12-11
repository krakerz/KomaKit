package rie_zel.komakit.plugin.host

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow

/** Persisted enable/disable and trust decisions; ids of external plugins are package names. */
interface PluginStateStore {
    val enabledIds: StateFlow<Set<String>>
    val disabledIds: StateFlow<Set<String>>

    /** Entries of the form `"<package>:<sha256>"`. */
    val trustedKeys: StateFlow<Set<String>>

    /** Moves [id] between the enabled and disabled sets, so an explicit choice overrides the default. */
    fun setEnabled(id: String, enabled: Boolean)

    /** Replaces any earlier entry of [packageName]. */
    fun trust(packageName: String, signatureSha256: String)

    fun revokeTrust(packageName: String)
}

class PreferencePluginStateStore(
    private val preferences: PluginPreferences,
    scope: CoroutineScope,
) : PluginStateStore {
    override val enabledIds: StateFlow<Set<String>> = preferences.enabledPlugins.stateIn(scope)
    override val disabledIds: StateFlow<Set<String>> = preferences.disabledPlugins.stateIn(scope)
    override val trustedKeys: StateFlow<Set<String>> = preferences.trustedPlugins.stateIn(scope)

    override fun setEnabled(id: String, enabled: Boolean) {
        val (add, remove) = if (enabled) {
            preferences.enabledPlugins to preferences.disabledPlugins
        } else {
            preferences.disabledPlugins to preferences.enabledPlugins
        }
        add.set(add.get() + id)
        remove.set(remove.get() - id)
    }

    override fun trust(packageName: String, signatureSha256: String) {
        val pref = preferences.trustedPlugins
        pref.set(pref.get().filterNot { it.startsWith("$packageName:") }.toSet() + "$packageName:$signatureSha256")
    }

    override fun revokeTrust(packageName: String) {
        val pref = preferences.trustedPlugins
        pref.set(pref.get().filterNot { it.startsWith("$packageName:") }.toSet())
    }
}
