package eu.kanade.presentation.more.settings.screen.plugins

import androidx.compose.runtime.Immutable
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.ImmutableMap
import kotlinx.collections.immutable.ImmutableSet
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.persistentSetOf
import kotlinx.collections.immutable.toImmutableList
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.host.PluginEntry
import rie_zel.komakit.plugin.host.PluginOrigin
import rie_zel.komakit.plugin.host.PluginStatus
import rie_zel.komakit.plugin.host.TrustState
import tachiyomi.domain.category.model.Category
import kotlin.math.roundToInt

enum class PluginOriginUi { BUNDLED, EXTERNAL }

@Immutable
data class PluginRowUi(
    val id: String,
    val name: String,
    val version: String,
    val description: String,
    val origin: PluginOriginUi,
    val enabled: Boolean,
    val trust: TrustState,
    val status: PluginStatus,
    val isActive: Boolean,
    val hasSettings: Boolean,
    val capabilities: ImmutableList<Capability>,
    val packageName: String?,
    val signerFingerprint: String?,
    /** Null when no update check applies or nothing is newer; the row shows it by state. */
    val update: PluginUpdateUi? = null,
    val changelog: String? = null,
    val changelogVersion: String? = null,
    val releaseLink: String? = null,
)

sealed interface PluginUpdateUi {
    data object Checking : PluginUpdateUi

    @Immutable
    data class Available(val version: String) : PluginUpdateUi

    /** [progress] is 0..1. */
    @Immutable
    data class Downloading(val progress: Float) : PluginUpdateUi

    @Immutable
    data class Failed(val message: String) : PluginUpdateUi
}

@Immutable
data class PluginsScreenState(
    val loading: Boolean = true,
    val plugins: ImmutableList<PluginRowUi> = persistentListOf(),
    val dialog: PluginsDialog? = null,
)

sealed interface PluginsDialog {
    @Immutable
    data class Trust(val row: PluginRowUi) : PluginsDialog

    @Immutable
    data class RevokeTrust(val row: PluginRowUi) : PluginsDialog

    @Immutable
    data class ClearCaches(val plugins: ImmutableList<PluginRowUi>) : PluginsDialog

    @Immutable
    data class Changelog(val row: PluginRowUi) : PluginsDialog
}

sealed interface PluginSettingsState {
    data object Loading : PluginSettingsState

    data object Unavailable : PluginSettingsState

    @Immutable
    data class Loaded(
        val name: String,
        val items: ImmutableList<SettingItem>,
        val values: ImmutableMap<String, SettingValue>,
        val showAutoEnableCategories: Boolean = false,
        val categories: ImmutableList<Category> = persistentListOf(),
        val autoEnableCategoryIds: ImmutableSet<String> = persistentSetOf(),
    ) : PluginSettingsState
}

enum class EnableAction { ENABLE, DISABLE, ASK_TRUST, BLOCKED }

fun PluginEntry.toRowUi(): PluginRowUi {
    val external = origin as? PluginOrigin.External
    return PluginRowUi(
        id = id,
        name = descriptor.name,
        version = descriptor.version,
        description = descriptor.description,
        origin = if (external != null) PluginOriginUi.EXTERNAL else PluginOriginUi.BUNDLED,
        enabled = enabled,
        trust = trust,
        status = status,
        isActive = isActive,
        hasSettings = Capability.SETTINGS in descriptor.capabilities,
        capabilities = descriptor.capabilities.toImmutableList(),
        packageName = external?.packageName,
        signerFingerprint = formatFingerprint(external?.signatureSha256),
    )
}

/** Uppercase hex with a `:` between every byte, or null when [sha256Hex] is null or blank. */
fun formatFingerprint(sha256Hex: String?): String? {
    if (sha256Hex.isNullOrBlank()) return null
    return sha256Hex.uppercase().chunked(2).joinToString(":")
}

fun enableAction(row: PluginRowUi, wantEnabled: Boolean): EnableAction = when {
    !wantEnabled -> EnableAction.DISABLE
    row.status !is PluginStatus.Ready -> EnableAction.BLOCKED
    row.trust == TrustState.UNTRUSTED -> EnableAction.ASK_TRUST
    else -> EnableAction.ENABLE
}

fun SettingItem.defaultValue(): SettingValue? = when (this) {
    is SettingItem.Header -> null
    is SettingItem.Toggle -> SettingValue.Bool(default)
    is SettingItem.Text -> SettingValue.Str(default)
    is SettingItem.Choice -> SettingValue.Str(default)
    is SettingItem.Slider -> SettingValue.Num(default.toDouble())
}

/** Clamps [v] into min..max and rounds it to the nearest step from min. */
fun snapSlider(v: Float, item: SettingItem.Slider): Float {
    val clamped = v.coerceIn(item.min, item.max)
    if (item.step <= 0f) return clamped
    val snapped = item.min + ((clamped - item.min) / item.step).roundToInt() * item.step
    return snapped.coerceIn(item.min, item.max)
}

/** The selected option value; the item's default when [v] is not one of its options. */
fun choiceValue(v: SettingValue?, item: SettingItem.Choice): String {
    val value = (v as? SettingValue.Str)?.value
    return if (value != null && item.options.any { it.value == value }) value else item.default
}
