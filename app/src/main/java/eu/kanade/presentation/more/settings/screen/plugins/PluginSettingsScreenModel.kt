package eu.kanade.presentation.more.settings.screen.plugins

import android.app.Application
import cafe.adriel.voyager.core.model.StateScreenModel
import cafe.adriel.voyager.core.model.screenModelScope
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.collections.immutable.toImmutableList
import kotlinx.collections.immutable.toImmutableMap
import kotlinx.collections.immutable.toImmutableSet
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.host.ClearCacheResult
import rie_zel.komakit.plugin.host.PluginHost
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.core.common.util.lang.withUIContext
import tachiyomi.domain.category.interactor.GetCategories
import tachiyomi.domain.category.model.Category
import tachiyomi.i18n.kmk.KMR
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

@OptIn(ExperimentalCoroutinesApi::class)
class PluginSettingsScreenModel(
    private val pluginId: String,
    private val host: PluginHost = Injekt.get(),
    private val context: Application = Injekt.get(),
    private val getCategories: GetCategories = Injekt.get(),
) : StateScreenModel<PluginSettingsState>(PluginSettingsState.Loading) {

    private var items: List<SettingItem> = emptyList()

    init {
        screenModelScope.launch {
            host.entries
                .map { list -> list.firstOrNull { it.id == pluginId }?.takeIf { it.isActive } }
                .distinctUntilChanged()
                .flatMapLatest { entry ->
                    flow {
                        val schema = entry?.let { host.settingsSchema(pluginId) }
                        if (entry == null || schema == null) {
                            items = emptyList()
                            emit(PluginSettingsState.Unavailable)
                            return@flow
                        }
                        items = schema.items
                        val name = entry.descriptor.name
                        val showAutoEnable = Capability.READER_OVERLAY in entry.descriptor.capabilities
                        if (showAutoEnable) {
                            emitAll(
                                combine(
                                    valuesOf(schema.items),
                                    getCategories.subscribe(),
                                    host.autoEnableCategories(pluginId).changes(),
                                ) { values, categories, autoEnableIds ->
                                    val validIds = categories.mapTo(HashSet()) { it.id.toString() }
                                    validIds.add(Category.UNCATEGORIZED_ID.toString())
                                    val prunedIds = autoEnableIds.intersect(validIds)
                                    if (prunedIds != autoEnableIds) {
                                        host.autoEnableCategories(pluginId).set(prunedIds)
                                    }
                                    PluginSettingsState.Loaded(
                                        name = name,
                                        items = schema.items.toImmutableList(),
                                        values = values.toImmutableMap(),
                                        showAutoEnableCategories = true,
                                        categories = categories.toImmutableList(),
                                        autoEnableCategoryIds = prunedIds.toImmutableSet(),
                                    )
                                },
                            )
                        } else {
                            emitAll(
                                valuesOf(schema.items).map {
                                    PluginSettingsState.Loaded(name, schema.items.toImmutableList(), it.toImmutableMap())
                                },
                            )
                        }
                    }
                }
                .collect { mutableState.value = it }
        }
    }

    fun update(key: String, value: SettingValue) {
        val item = items.firstOrNull { it.key == key && it !is SettingItem.Header } ?: return
        val stored = if (item is SettingItem.Slider && value is SettingValue.Num) {
            SettingValue.Num(snapSlider(value.value.toFloat(), item).toDouble())
        } else {
            value
        }
        screenModelScope.launchIO { host.updateSetting(pluginId, key, stored) }
    }

    fun updateAutoEnableCategories(categoryIds: Set<String>) {
        host.autoEnableCategories(pluginId).set(categoryIds)
    }

    fun clearCache() {
        screenModelScope.launchIO {
            val message = when (host.clearPluginCache(pluginId)) {
                ClearCacheResult.Cleared -> KMR.strings.plugin_cache_cleared
                ClearCacheResult.NotSupported -> KMR.strings.plugin_cache_not_supported
                ClearCacheResult.Unavailable, ClearCacheResult.Failed -> KMR.strings.plugin_cache_clear_failed
            }
            withUIContext { context.toast(message) }
        }
    }

    private fun valuesOf(items: List<SettingItem>): Flow<Map<String, SettingValue>> {
        val flows = items.filter { it !is SettingItem.Header }.map { item ->
            host.settingValue(pluginId, item).changes().map { item.key to it }
        }
        if (flows.isEmpty()) return flowOf(emptyMap())
        return combine(flows) { it.toMap() }
    }
}
