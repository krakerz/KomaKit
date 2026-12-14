package eu.kanade.presentation.more.settings.screen.plugins

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.tooling.preview.PreviewLightDark
import androidx.compose.ui.unit.dp
import cafe.adriel.voyager.core.model.rememberScreenModel
import cafe.adriel.voyager.navigator.LocalNavigator
import cafe.adriel.voyager.navigator.currentOrThrow
import eu.kanade.presentation.components.AppBar
import eu.kanade.presentation.components.AppBarActions
import eu.kanade.presentation.manga.components.MarkdownRender
import eu.kanade.presentation.more.settings.Preference
import eu.kanade.presentation.more.settings.screen.SearchableSettings
import eu.kanade.presentation.theme.TachiyomiPreviewTheme
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import org.intellij.markdown.flavours.gfm.GFMFlavourDescriptor
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.host.PluginHost
import rie_zel.komakit.plugin.host.PluginStatus
import rie_zel.komakit.plugin.host.TrustState
import rie_zel.komakit.ui.icons.lucide.LucideIcons
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.components.material.Scaffold
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource
import tachiyomi.presentation.core.screens.EmptyScreen
import tachiyomi.presentation.core.screens.LoadingScreen
import tachiyomi.presentation.core.util.secondaryItemAlpha
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

object SettingsPluginsScreen : SearchableSettings {
    @Suppress("unused")
    private fun readResolve(): Any = SettingsPluginsScreen

    @ReadOnlyComposable
    @Composable
    override fun getTitleRes() = KMR.strings.pref_category_plugins

    @Composable
    override fun getPreferences(): List<Preference> {
        val entries by remember { Injekt.get<PluginHost>().entries }.collectAsState()
        return buildList {
            add(
                Preference.PreferenceItem.TextPreference(
                    title = stringResource(KMR.strings.pref_category_plugins),
                ),
            )
            add(
                Preference.PreferenceItem.TextPreference(
                    title = stringResource(KMR.strings.action_revoke_trust),
                ),
            )
            entries.forEach { entry ->
                add(
                    Preference.PreferenceItem.TextPreference(
                        title = entry.descriptor.name,
                        subtitle = entry.descriptor.description,
                    ),
                )
            }
        }
    }

    @Composable
    override fun Content() {
        val navigator = LocalNavigator.currentOrThrow
        val screenModel = rememberScreenModel { PluginsScreenModel() }
        val state by screenModel.state.collectAsState()

        SettingsPluginsContent(
            state = state,
            onBack = navigator::pop,
            onRefresh = screenModel::refresh,
            onToggle = screenModel::onToggle,
            onOpenSettings = { id -> navigator.push(PluginSettingsScreen(id)) },
            onAskRevoke = screenModel::askRevoke,
            onInstallUpdate = screenModel::installUpdate,
            onClearCache = screenModel::clearCache,
            onClearAllCaches = screenModel::requestClearCaches,
            onShowChangelog = screenModel::showChangelog,
            onUninstall = screenModel::uninstall,
        )

        when (val dialog = state.dialog) {
            null -> {}
            is PluginsDialog.Trust -> {
                PluginTrustDialog(
                    row = dialog.row,
                    onConfirm = { screenModel.confirmTrust(dialog.row.id) },
                    onDismissRequest = screenModel::dismissDialog,
                )
            }
            is PluginsDialog.RevokeTrust -> {
                PluginRevokeTrustDialog(
                    row = dialog.row,
                    onConfirm = { screenModel.confirmRevoke(dialog.row.id) },
                    onDismissRequest = screenModel::dismissDialog,
                )
            }
            is PluginsDialog.ClearCaches -> {
                ClearPluginCachesDialog(
                    plugins = dialog.plugins,
                    onConfirm = screenModel::clearSelectedCaches,
                    onDismiss = screenModel::dismissDialog,
                )
            }
            is PluginsDialog.Changelog -> {
                PluginChangelogDialog(
                    row = dialog.row,
                    onDismiss = screenModel::dismissDialog,
                )
            }
        }
    }
}

@Composable
internal fun SettingsPluginsContent(
    state: PluginsScreenState,
    onBack: () -> Unit,
    onRefresh: () -> Unit,
    onToggle: (String, Boolean) -> Unit,
    onOpenSettings: (String) -> Unit,
    onAskRevoke: (PluginRowUi) -> Unit,
    onInstallUpdate: (String) -> Unit = {},
    onClearCache: (String) -> Unit = {},
    onClearAllCaches: () -> Unit = {},
    onShowChangelog: (PluginRowUi) -> Unit = {},
    onUninstall: (String) -> Unit = {},
) {
    val hasActivePlugin = state.plugins.any { it.isActive }
    Scaffold(
        topBar = { scrollBehavior ->
            AppBar(
                title = stringResource(KMR.strings.pref_category_plugins),
                navigateUp = onBack,
                actions = {
                    AppBarActions(
                        buildList {
                            add(
                                AppBar.Action(
                                    title = stringResource(KMR.strings.plugins_refresh),
                                    icon = Icons.Outlined.Refresh,
                                    onClick = onRefresh,
                                ),
                            )
                            if (hasActivePlugin) {
                                add(
                                    AppBar.Action(
                                        title = stringResource(KMR.strings.plugin_clear_all_caches),
                                        icon = Icons.Outlined.DeleteSweep,
                                        onClick = onClearAllCaches,
                                    ),
                                )
                            }
                        }.toImmutableList(),
                    )
                },
                scrollBehavior = scrollBehavior,
            )
        },
    ) { contentPadding ->
        when {
            state.loading -> {
                LoadingScreen(modifier = Modifier.padding(contentPadding))
            }
            state.plugins.isEmpty() -> {
                EmptyScreen(
                    stringRes = KMR.strings.plugins_empty,
                    modifier = Modifier.padding(contentPadding),
                    help = {
                        Text(
                            text = stringResource(KMR.strings.plugins_empty_hint),
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.secondaryItemAlpha(),
                        )
                    },
                )
            }
            else -> {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(
                        top = contentPadding.calculateTopPadding(),
                        bottom = contentPadding.calculateBottomPadding() + MaterialTheme.padding.medium,
                    ),
                ) {
                    items(
                        items = state.plugins,
                        key = { it.id },
                    ) { row ->
                        PluginListItem(
                            row = row,
                            onToggle = { enabled -> onToggle(row.id, enabled) },
                            onClick = { if (row.hasSettings) onOpenSettings(row.id) },
                            onAskRevoke = { onAskRevoke(row) },
                            onInstallUpdate = { onInstallUpdate(row.id) },
                            onClearCache = { onClearCache(row.id) },
                            onShowChangelog = { onShowChangelog(row) },
                            onUninstall = { row.packageName?.let(onUninstall) },
                        )
                        HorizontalDivider()
                    }
                }
            }
        }
    }
}

@Composable
private fun PluginListItem(
    row: PluginRowUi,
    onToggle: (Boolean) -> Unit,
    onClick: () -> Unit,
    onAskRevoke: () -> Unit,
    onInstallUpdate: () -> Unit,
    onClearCache: () -> Unit,
    onShowChangelog: () -> Unit,
    onUninstall: () -> Unit,
) {
    var menuExpanded by remember { mutableStateOf(false) }
    val canClearCache = row.isActive
    val canRevoke = row.origin == PluginOriginUi.EXTERNAL && row.trust == TrustState.TRUSTED
    val canUninstall = row.origin == PluginOriginUi.EXTERNAL && row.packageName != null
    val hasMenu = canClearCache || canRevoke || canUninstall
    val switchEnabled = row.enabled || row.status is PluginStatus.Ready

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = row.hasSettings, onClick = onClick)
            .padding(horizontal = MaterialTheme.padding.medium, vertical = MaterialTheme.padding.small),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(MaterialTheme.padding.extraSmall),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
            ) {
                Text(
                    text = row.name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                Text(
                    text = row.version,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            OriginChip(
                text = when (row.origin) {
                    PluginOriginUi.BUNDLED -> stringResource(KMR.strings.plugin_origin_bundled)
                    PluginOriginUi.EXTERNAL -> row.packageName ?: stringResource(KMR.strings.plugin_origin_external)
                },
            )

            if (row.description.isNotBlank()) {
                Text(
                    text = row.description,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            val statusText = when (val status = row.status) {
                is PluginStatus.Incompatible -> stringResource(KMR.strings.plugin_status_incompatible, status.reason)
                is PluginStatus.Error -> stringResource(KMR.strings.plugin_status_error, status.message)
                PluginStatus.Ready -> if (row.trust == TrustState.UNTRUSTED) {
                    stringResource(KMR.strings.plugin_untrusted)
                } else {
                    null
                }
            }
            if (statusText != null) {
                val isError = row.status !is PluginStatus.Ready
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    if (!isError) {
                        Icon(
                            imageVector = LucideIcons.ShieldAlert,
                            contentDescription = null,
                            modifier = Modifier.size(14.dp),
                            tint = MaterialTheme.colorScheme.tertiary,
                        )
                    }
                    Text(
                        text = statusText,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.tertiary,
                    )
                }
            }

            row.update?.let { update ->
                PluginUpdateRow(
                    update = update,
                    onInstallUpdate = onInstallUpdate,
                )
            }
        }

        if (row.changelog != null || row.releaseLink != null) {
            IconButton(
                onClick = onShowChangelog,
                modifier = Modifier.size(32.dp),
            ) {
                Icon(
                    imageVector = Icons.Outlined.Description,
                    contentDescription = stringResource(KMR.strings.plugin_changelog),
                    modifier = Modifier.size(18.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (row.hasSettings) {
            Icon(
                imageVector = Icons.Outlined.Settings,
                contentDescription = stringResource(KMR.strings.plugin_settings),
                modifier = Modifier
                    .padding(horizontal = MaterialTheme.padding.extraSmall)
                    .size(18.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        if (hasMenu) {
            Box {
                IconButton(onClick = { menuExpanded = true }) {
                    Icon(
                        imageVector = Icons.Outlined.MoreVert,
                        contentDescription = null,
                    )
                }
                DropdownMenu(
                    expanded = menuExpanded,
                    onDismissRequest = { menuExpanded = false },
                ) {
                    if (canClearCache) {
                        DropdownMenuItem(
                            text = { Text(text = stringResource(KMR.strings.plugin_clear_cache)) },
                            onClick = {
                                menuExpanded = false
                                onClearCache()
                            },
                        )
                    }
                    if (canRevoke) {
                        DropdownMenuItem(
                            text = { Text(text = stringResource(KMR.strings.action_revoke_trust)) },
                            onClick = {
                                menuExpanded = false
                                onAskRevoke()
                            },
                        )
                    }
                    if (canUninstall) {
                        DropdownMenuItem(
                            text = { Text(text = stringResource(KMR.strings.plugin_uninstall)) },
                            onClick = {
                                menuExpanded = false
                                onUninstall()
                            },
                        )
                    }
                }
            }
        } else {
            Spacer(modifier = Modifier.size(48.dp))
        }

        Spacer(modifier = Modifier.width(MaterialTheme.padding.extraSmall))
        Switch(
            checked = row.enabled,
            onCheckedChange = onToggle,
            enabled = switchEnabled,
        )
    }
}

@Composable
private fun PluginUpdateRow(
    update: PluginUpdateUi,
    onInstallUpdate: () -> Unit,
) {
    when (update) {
        PluginUpdateUi.Checking -> {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                CircularProgressIndicator(
                    modifier = Modifier.size(14.dp),
                    strokeWidth = 2.dp,
                )
                Text(
                    text = stringResource(KMR.strings.plugin_update_checking),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        is PluginUpdateUi.Available -> {
            PluginUpdateActionRow(
                text = stringResource(KMR.strings.plugin_update_available, update.version),
                color = MaterialTheme.colorScheme.primary,
                onInstallUpdate = onInstallUpdate,
            )
        }
        is PluginUpdateUi.Downloading -> {
            LinearProgressIndicator(
                progress = { update.progress.coerceIn(0f, 1f) },
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = MaterialTheme.padding.extraSmall),
            )
        }
        is PluginUpdateUi.Failed -> {
            PluginUpdateActionRow(
                text = update.message,
                color = MaterialTheme.colorScheme.error,
                onInstallUpdate = onInstallUpdate,
            )
        }
    }
}

@Composable
private fun PluginUpdateActionRow(
    text: String,
    color: Color,
    onInstallUpdate: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.bodySmall,
            color = color,
            modifier = Modifier.weight(1f),
        )
        TextButton(
            onClick = onInstallUpdate,
            contentPadding = PaddingValues(horizontal = MaterialTheme.padding.small),
        ) {
            Text(text = stringResource(KMR.strings.plugin_update_action))
        }
    }
}

@Composable
private fun OriginChip(text: String) {
    Surface(
        shape = MaterialTheme.shapes.extraSmall,
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
        )
    }
}

@Composable
private fun PluginChangelogDialog(
    row: PluginRowUi,
    onDismiss: () -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    val version = row.changelogVersion?.takeIf { it.isNotBlank() } ?: row.version
    val body = row.changelog?.takeIf { it.isNotBlank() }
        ?: stringResource(KMR.strings.plugin_changelog_empty)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                text = "${row.name} · v$version",
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
            ) {
                MarkdownRender(
                    content = body,
                    flavour = remember { GFMFlavourDescriptor() },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text(text = stringResource(MR.strings.action_close))
            }
        },
        dismissButton = row.releaseLink?.takeIf { it.isNotBlank() }?.let { url ->
            {
                TextButton(
                    onClick = {
                        uriHandler.openUri(url)
                        onDismiss()
                    },
                ) {
                    Text(text = stringResource(KMR.strings.plugin_changelog_open_release))
                }
            }
        },
    )
}

@PreviewLightDark
@Composable
private fun SettingsPluginsEmptyPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(loading = false, plugins = persistentListOf()),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@PreviewLightDark
@Composable
private fun SettingsPluginsListPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(
                    PluginRowUi(
                        id = "demo",
                        name = "Demo overlay (debug)",
                        version = "0.1.0",
                        description = "Bundled sample overlay plugin",
                        origin = PluginOriginUi.BUNDLED,
                        enabled = true,
                        trust = TrustState.NOT_REQUIRED,
                        status = PluginStatus.Ready,
                        isActive = true,
                        hasSettings = true,
                        capabilities = persistentListOf(Capability.READER_OVERLAY, Capability.SETTINGS),
                        packageName = null,
                        signerFingerprint = null,
                    ),
                    PluginRowUi(
                        id = "ext.trusted",
                        name = "Fukidashi Translator",
                        version = "1.2.0",
                        description = "Live OCR and bubble translation",
                        origin = PluginOriginUi.EXTERNAL,
                        enabled = true,
                        trust = TrustState.TRUSTED,
                        status = PluginStatus.Ready,
                        isActive = true,
                        hasSettings = true,
                        capabilities = persistentListOf(Capability.READER_OVERLAY, Capability.SETTINGS),
                        packageName = "rie_zel.fukidashi",
                        signerFingerprint = "AA:BB:CC",
                    ),
                    PluginRowUi(
                        id = "ext.untrusted",
                        name = "Community Tracker",
                        version = "0.9.1",
                        description = "Syncs progress to external tracker",
                        origin = PluginOriginUi.EXTERNAL,
                        enabled = false,
                        trust = TrustState.UNTRUSTED,
                        status = PluginStatus.Ready,
                        isActive = false,
                        hasSettings = false,
                        capabilities = persistentListOf(Capability.TRACKER),
                        packageName = "org.example.tracker",
                        signerFingerprint = "11:22:33",
                    ),
                    PluginRowUi(
                        id = "ext.incompatible",
                        name = "Legacy Filter",
                        version = "0.2.0",
                        description = "Older API v0 plugin",
                        origin = PluginOriginUi.EXTERNAL,
                        enabled = false,
                        trust = TrustState.TRUSTED,
                        status = PluginStatus.Incompatible("Requires API v2"),
                        isActive = false,
                        hasSettings = false,
                        capabilities = persistentListOf(Capability.BROWSE_FEATURE),
                        packageName = "org.example.legacy",
                        signerFingerprint = "44:55:66",
                    ),
                ),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

private fun previewPluginUpdateRow(update: PluginUpdateUi) = PluginRowUi(
    id = "ext.fukidashi",
    name = "Fukidashi Translator",
    version = "1.2.0",
    description = "Live OCR and bubble translation",
    origin = PluginOriginUi.EXTERNAL,
    enabled = true,
    trust = TrustState.TRUSTED,
    status = PluginStatus.Ready,
    isActive = true,
    hasSettings = true,
    capabilities = persistentListOf(Capability.READER_OVERLAY, Capability.SETTINGS),
    packageName = "rie_zel.fukidashi",
    signerFingerprint = "AA:BB:CC",
    update = update,
)

@PreviewLightDark
@Composable
private fun SettingsPluginsUpdateCheckingPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(previewPluginUpdateRow(PluginUpdateUi.Checking)),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@PreviewLightDark
@Composable
private fun SettingsPluginsUpdateAvailablePreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(previewPluginUpdateRow(PluginUpdateUi.Available("1.3.0"))),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@PreviewLightDark
@Composable
private fun SettingsPluginsUpdateDownloadingPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(previewPluginUpdateRow(PluginUpdateUi.Downloading(0.6f))),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@PreviewLightDark
@Composable
private fun SettingsPluginsUpdateFailedPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(
                    previewPluginUpdateRow(
                        PluginUpdateUi.Failed("Update failed: The downloaded file is not signed with the installed plugin's key"),
                    ),
                ),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@Preview(widthDp = 360)
@Composable
private fun SettingsPluginsUpdateNarrowPreview() {
    TachiyomiPreviewTheme {
        SettingsPluginsContent(
            state = PluginsScreenState(
                loading = false,
                plugins = persistentListOf(
                    previewPluginUpdateRow(PluginUpdateUi.Checking).copy(id = "checking"),
                    previewPluginUpdateRow(PluginUpdateUi.Available("1.3.0")).copy(id = "available"),
                    previewPluginUpdateRow(PluginUpdateUi.Downloading(0.6f)).copy(id = "downloading"),
                    previewPluginUpdateRow(
                        PluginUpdateUi.Failed("Update failed: The downloaded file is not signed with the installed plugin's key"),
                    ).copy(id = "failed"),
                ),
            ),
            onBack = {},
            onRefresh = {},
            onToggle = { _, _ -> },
            onOpenSettings = {},
            onAskRevoke = {},
        )
    }
}

@Composable
fun ClearPluginCachesDialog(
    plugins: ImmutableList<PluginRowUi>,
    onConfirm: (Set<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    var selected by remember(plugins) { mutableStateOf(plugins.map { it.id }.toSet()) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(text = stringResource(KMR.strings.plugin_clear_caches_title))
        },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
            ) {
                plugins.forEach { plugin ->
                    val checked = plugin.id in selected
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                selected = if (checked) selected - plugin.id else selected + plugin.id
                            }
                            .padding(vertical = MaterialTheme.padding.extraSmall),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(
                            checked = checked,
                            onCheckedChange = null,
                        )
                        Spacer(modifier = Modifier.width(MaterialTheme.padding.small))
                        Text(
                            text = plugin.name,
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onConfirm(selected) },
                enabled = selected.isNotEmpty(),
            ) {
                Text(text = stringResource(KMR.strings.action_clear))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(text = stringResource(MR.strings.action_cancel))
            }
        },
    )
}

@PreviewLightDark
@Composable
private fun ClearPluginCachesDialogPreview() {
    TachiyomiPreviewTheme {
        ClearPluginCachesDialog(
            plugins = persistentListOf(
                previewPluginUpdateRow(PluginUpdateUi.Available("1.3.0")).copy(
                    id = "demo",
                    name = "Demo overlay",
                ),
                previewPluginUpdateRow(PluginUpdateUi.Checking).copy(
                    id = "ext.fukidashi",
                    name = "Fukidashi Translator",
                ),
            ),
            onConfirm = {},
            onDismiss = {},
        )
    }
}
