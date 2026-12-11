
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema

interface PluginSettingsProvider {
    suspend fun settingsSchema(): SettingsSchema

    /** Called with all current values after the host stores a change. */
    suspend fun onSettingsChanged(values: Map<String, SettingValue>)
}
