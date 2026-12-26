package eu.kanade.presentation.more.settings.screen.plugins

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.PreviewLightDark
import cafe.adriel.voyager.core.model.rememberScreenModel
import cafe.adriel.voyager.core.screen.Screen
import cafe.adriel.voyager.navigator.LocalNavigator
import cafe.adriel.voyager.navigator.currentOrThrow
import eu.kanade.presentation.category.visualName
import eu.kanade.presentation.components.AppBar
import eu.kanade.presentation.components.AppBarActions
import eu.kanade.presentation.more.settings.LocalPreferenceHighlighted
import eu.kanade.presentation.more.settings.screen.SearchableSettings
import eu.kanade.presentation.more.settings.widget.PreferenceGroupHeader
import eu.kanade.presentation.more.settings.widget.TextPreferenceWidget
import eu.kanade.presentation.theme.TachiyomiPreviewTheme
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.ImmutableSet
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.persistentMapOf
import kotlinx.coroutines.delay
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingOption
import rie_zel.komakit.plugin.api.model.SettingValue
import tachiyomi.domain.category.model.Category
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.components.material.Scaffold
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource
import tachiyomi.presentation.core.screens.EmptyScreen
import tachiyomi.presentation.core.screens.LoadingScreen
import kotlin.time.Duration.Companion.seconds

class PluginSettingsScreen(val pluginId: String) : Screen {

    @Composable
    override fun Content() {
        val navigator = LocalNavigator.currentOrThrow
        val screenModel = rememberScreenModel(tag = pluginId) { PluginSettingsScreenModel(pluginId) }
        val state by screenModel.state.collectAsState()

        PluginSettingsContent(
            state = state,
            onBack = navigator::pop,
            onUpdate = screenModel::update,
            onClearCache = screenModel::clearCache,
            onUpdateAutoEnableCategories = screenModel::updateAutoEnableCategories,
        )
    }
}

@Composable
internal fun PluginSettingsContent(
    state: PluginSettingsState,
    onBack: () -> Unit,
    onUpdate: (String, SettingValue) -> Unit,
    onClearCache: () -> Unit = {},
    onUpdateAutoEnableCategories: (Set<String>) -> Unit = {},
) {
    val title = when (state) {
        is PluginSettingsState.Loaded -> state.name
        else -> stringResource(KMR.strings.plugin_settings)
    }

    Scaffold(
        topBar = { scrollBehavior ->
            AppBar(
                title = title,
                navigateUp = onBack,
                actions = {
                    if (state is PluginSettingsState.Loaded) {
                        AppBarActions(
                            persistentListOf(
                                AppBar.Action(
                                    title = stringResource(KMR.strings.plugin_clear_cache),
                                    icon = Icons.Outlined.DeleteSweep,
                                    onClick = onClearCache,
                                ),
                            ),
                        )
                    }
                },
                scrollBehavior = scrollBehavior,
            )
        },
    ) { contentPadding ->
        when (state) {
            PluginSettingsState.Loading -> {
                LoadingScreen(modifier = Modifier.padding(contentPadding))
            }

            PluginSettingsState.Unavailable -> {
                EmptyScreen(
                    stringRes = KMR.strings.plugin_settings_unavailable,
                    modifier = Modifier.padding(contentPadding),
                )
            }

            is PluginSettingsState.Loaded -> {
                val listState = rememberLazyListState()
                val highlightKey = remember { SearchableSettings.highlightKey }
                if (highlightKey != null) {
                    LaunchedEffect(state.items) {
                        val index = state.items.indexOfFirst {
                            it !is SettingItem.Header && it.title == highlightKey
                        }
                        if (index >= 0) {
                            delay(0.5.seconds)
                            listState.animateScrollToItem(index)
                        }
                        SearchableSettings.highlightKey = null
                    }
                }

                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    state = listState,
                    contentPadding = PaddingValues(
                        top = contentPadding.calculateTopPadding(),
                        bottom = contentPadding.calculateBottomPadding() + androidx.compose.material3.MaterialTheme.padding.medium,
                    ),
                ) {
                    items(
                        items = state.items,
                        key = { item -> "${item::class.simpleName}:${item.key}:${item.title}" },
                    ) { item ->
                        val highlighted = item !is SettingItem.Header && item.title == highlightKey
                        CompositionLocalProvider(LocalPreferenceHighlighted provides highlighted) {
                            PluginSettingItem(
                                item = item,
                                value = state.values[item.key],
                                onUpdate = onUpdate,
                            )
                        }
                    }

                    if (state.showAutoEnableCategories) {
                        item(key = "host:auto_enable_header") {
                            PreferenceGroupHeader(title = stringResource(KMR.strings.plugin_auto_enable_header))
                        }
                        item(key = "host:auto_enable_categories") {
                            AutoEnableCategoriesItem(
                                categories = state.categories,
                                selectedIds = state.autoEnableCategoryIds,
                                onConfirm = onUpdateAutoEnableCategories,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun AutoEnableCategoriesItem(
    categories: ImmutableList<Category>,
    selectedIds: ImmutableSet<String>,
    onConfirm: (Set<String>) -> Unit,
) {
    var showDialog by remember { mutableStateOf(false) }
    val selectedLabels = selectedIds
        .mapNotNull { id -> categories.find { it.id.toString() == id } }
        .sortedBy { it.order }
        .map { it.visualName }
    val subtitle = if (selectedLabels.isEmpty()) {
        stringResource(KMR.strings.plugin_auto_enable_categories_all)
    } else {
        selectedLabels.joinToString()
    }

    TextPreferenceWidget(
        title = stringResource(KMR.strings.plugin_auto_enable_categories),
        subtitle = subtitle,
        onPreferenceClick = { showDialog = true },
    )

    if (showDialog) {
        var draft by remember(selectedIds) { mutableStateOf(selectedIds.toSet()) }
        AlertDialog(
            onDismissRequest = { showDialog = false },
            title = { Text(text = stringResource(KMR.strings.plugin_auto_enable_categories)) },
            text = {
                Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                    categories.forEach { category ->
                        val id = category.id.toString()
                        val checked = id in draft
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    draft = if (checked) draft - id else draft + id
                                }
                                .padding(vertical = MaterialTheme.padding.extraSmall),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Checkbox(
                                checked = checked,
                                onCheckedChange = { isChecked ->
                                    draft = if (isChecked) draft + id else draft - id
                                },
                            )
                            Text(
                                text = category.visualName,
                                modifier = Modifier.padding(start = MaterialTheme.padding.small),
                            )
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        onConfirm(draft)
                        showDialog = false
                    },
                ) {
                    Text(text = stringResource(MR.strings.action_ok))
                }
            },
            dismissButton = {
                TextButton(onClick = { showDialog = false }) {
                    Text(text = stringResource(MR.strings.action_cancel))
                }
            },
        )
    }
}

@PreviewLightDark
@Composable
private fun PluginSettingsSchemaPreview() {
    TachiyomiPreviewTheme {
        PluginSettingsContent(
            state = PluginSettingsState.Loaded(
                name = "Demo overlay (debug)",
                items = persistentListOf(
                    SettingItem.Header(title = "Overlay"),
                    SettingItem.Toggle(
                        key = "second_box",
                        title = "Second box",
                        summary = "Draw a vertical-text patch box",
                        default = true,
                    ),
                    SettingItem.Text(
                        key = "label",
                        title = "Label",
                        summary = "Custom prefix",
                        default = "Demo",
                    ),
                    SettingItem.Text(
                        key = "api_key",
                        title = "API key",
                        summary = "Secret token",
                        default = "secret-1234",
                        secret = true,
                    ),
                    SettingItem.Choice(
                        key = "patch_color",
                        title = "Patch color",
                        summary = "Background for the second box",
                        options = listOf(
                            SettingOption("white", "White"),
                            SettingOption("yellow", "Yellow"),
                            SettingOption("blue", "Blue"),
                        ),
                        default = "white",
                    ),
                    SettingItem.Slider(
                        key = "font_scale",
                        title = "Font scale",
                        summary = "Multiplier for fitted text size",
                        min = 0.5f,
                        max = 2.0f,
                        step = 0.1f,
                        default = 1.0f,
                    ),
                ),
                values = persistentMapOf(
                    "second_box" to SettingValue.Bool(true),
                    "label" to SettingValue.Str("Demo"),
                    "api_key" to SettingValue.Str("secret-1234"),
                    "patch_color" to SettingValue.Str("yellow"),
                    "font_scale" to SettingValue.Num(1.2),
                ),
            ),
            onBack = {},
            onUpdate = { _, _ -> },
        )
    }
}
