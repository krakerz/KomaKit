package rie_zel.komakit.plugin.host

import rie_zel.komakit.plugin.api.ipc.PluginJson
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import tachiyomi.core.common.preference.Preference
import tachiyomi.core.common.preference.PreferenceStore

class PluginPreferences(private val preferenceStore: PreferenceStore) {

    val enabledPlugins: Preference<Set<String>> = preferenceStore.getStringSet("plugin_enabled_ids", emptySet())

    val disabledPlugins: Preference<Set<String>> = preferenceStore.getStringSet("plugin_disabled_ids", emptySet())

    /** `"<package>:<sha256>"` entries; app state, so it stays out of backups like extension trust. */
    val trustedPlugins: Preference<Set<String>> =
        preferenceStore.getStringSet(Preference.appStateKey("plugin_trusted"), emptySet())

    /** Category IDs (as strings) where [pluginId] auto-enables in the reader; empty = all categories. */
    fun autoEnableCategories(pluginId: String): Preference<Set<String>> =
        preferenceStore.getStringSet("plugin_auto_enable_categories_$pluginId", emptySet())

    /** A plugin setting, stored as a [PluginJson]-encoded [SettingValue]; secret text keys are private. */
    fun setting(pluginId: String, item: SettingItem): Preference<SettingValue> {
        val default = item.defaultValue()
        val key = "plugin_setting_${pluginId}_${item.key}"
        val secret = item is SettingItem.Text && item.secret
        return preferenceStore.getObjectFromString(
            key = if (secret) Preference.privateKey(key) else key,
            defaultValue = default,
            serializer = { PluginJson.encodeToString(SettingValue.serializer(), it) },
            deserializer = {
                try {
                    PluginJson.decodeFromString(SettingValue.serializer(), it)
                } catch (_: IllegalArgumentException) {
                    default
                }
            },
        )
    }
}

internal fun SettingItem.defaultValue(): SettingValue = when (this) {
    is SettingItem.Toggle -> SettingValue.Bool(default)
    is SettingItem.Text -> SettingValue.Str(default)
    is SettingItem.Choice -> SettingValue.Str(default)
    is SettingItem.Slider -> SettingValue.Num(default.toDouble())
    is SettingItem.Header -> SettingValue.Str("")
}
