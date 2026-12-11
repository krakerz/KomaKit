package eu.kanade.presentation.more.settings.screen.plugins

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import eu.kanade.presentation.more.settings.widget.EditTextPreferenceWidget
import eu.kanade.presentation.more.settings.widget.ListPreferenceWidget
import eu.kanade.presentation.more.settings.widget.PreferenceGroupHeader
import eu.kanade.presentation.more.settings.widget.PrefsHorizontalPadding
import eu.kanade.presentation.more.settings.widget.PrefsVerticalPadding
import eu.kanade.presentation.more.settings.widget.SwitchPreferenceWidget
import eu.kanade.presentation.more.settings.widget.TextPreferenceWidget
import eu.kanade.presentation.more.settings.widget.TitleFontSize
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import tachiyomi.i18n.MR
import tachiyomi.presentation.core.components.Pill
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource
import tachiyomi.presentation.core.util.secondaryItemAlpha
import java.util.Locale
import kotlin.math.roundToInt

@Composable
internal fun PluginSettingItem(
    item: SettingItem,
    value: SettingValue?,
    onUpdate: (String, SettingValue) -> Unit,
) {
    when (item) {
        is SettingItem.Header -> {
            PreferenceGroupHeader(title = item.title)
        }

        is SettingItem.Toggle -> {
            val checked = (value as? SettingValue.Bool)?.value ?: item.default
            SwitchPreferenceWidget(
                title = item.title,
                subtitle = item.summary,
                checked = checked,
                onCheckedChanged = { onUpdate(item.key, SettingValue.Bool(it)) },
            )
        }

        is SettingItem.Text -> {
            val current = (value as? SettingValue.Str)?.value ?: item.default
            if (item.secret) {
                SecretTextPreferenceItem(
                    title = item.title,
                    summary = item.summary,
                    value = current,
                    onConfirm = { onUpdate(item.key, SettingValue.Str(it)) },
                )
            } else {
                val subtitle = buildList {
                    if (!item.summary.isNullOrBlank()) add(item.summary)
                    if (current.isNotBlank()) add(current)
                }.joinToString("\n").ifBlank { null }
                EditTextPreferenceWidget(
                    title = item.title,
                    subtitle = subtitle,
                    icon = null,
                    value = current,
                    onConfirm = {
                        onUpdate(item.key, SettingValue.Str(it))
                        true
                    },
                )
            }
        }

        is SettingItem.Choice -> {
            val selected = choiceValue(value, item)
            val entries = remember(item.options) {
                item.options.associate { it.value to it.label }
            }
            val selectedLabel = entries[selected] ?: selected
            val subtitle = buildList {
                if (!item.summary.isNullOrBlank()) add(item.summary)
                add(selectedLabel)
            }.joinToString("\n")
            ListPreferenceWidget(
                value = selected,
                title = item.title,
                subtitle = subtitle,
                icon = null,
                entries = entries,
                onValueChange = { onUpdate(item.key, SettingValue.Str(it)) },
            )
        }

        is SettingItem.Slider -> {
            val current = snapSlider((value as? SettingValue.Num)?.value?.toFloat() ?: item.default, item)
            PluginSliderItem(
                item = item,
                value = current,
                onChange = { snapped -> onUpdate(item.key, SettingValue.Num(snapped.toDouble())) },
            )
        }
    }
}

@Composable
private fun SecretTextPreferenceItem(
    title: String,
    summary: String?,
    value: String,
    onConfirm: (String) -> Unit,
) {
    var isDialogShown by remember { mutableStateOf(false) }
    val masked = if (value.isBlank()) null else "••••••••"
    val subtitle = buildList {
        if (!summary.isNullOrBlank()) add(summary)
        if (masked != null) add(masked)
    }.joinToString("\n").ifBlank { null }

    TextPreferenceWidget(
        title = title,
        subtitle = subtitle,
        onPreferenceClick = { isDialogShown = true },
    )

    if (isDialogShown) {
        val onDismissRequest = { isDialogShown = false }
        var textFieldValue by rememberSaveable(stateSaver = TextFieldValue.Saver) {
            mutableStateOf(TextFieldValue(value))
        }
        AlertDialog(
            onDismissRequest = onDismissRequest,
            title = { Text(text = title) },
            text = {
                OutlinedTextField(
                    value = textFieldValue,
                    onValueChange = { textFieldValue = it },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    trailingIcon = {
                        if (textFieldValue.text.isNotEmpty()) {
                            IconButton(onClick = { textFieldValue = TextFieldValue("") }) {
                                Icon(imageVector = Icons.Filled.Cancel, contentDescription = null)
                            }
                        }
                    },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            },
            confirmButton = {
                TextButton(
                    enabled = textFieldValue.text != value,
                    onClick = {
                        onConfirm(textFieldValue.text)
                        onDismissRequest()
                    },
                ) {
                    Text(text = stringResource(MR.strings.action_ok))
                }
            },
            dismissButton = {
                TextButton(onClick = onDismissRequest) {
                    Text(text = stringResource(MR.strings.action_cancel))
                }
            },
        )
    }
}

@Composable
private fun PluginSliderItem(
    item: SettingItem.Slider,
    value: Float,
    onChange: (Float) -> Unit,
) {
    val haptic = LocalHapticFeedback.current
    val steps = remember(item.min, item.max, item.step) {
        if (item.step <= 0f) {
            0
        } else {
            val intervals = ((item.max - item.min) / item.step).roundToInt()
            if (intervals in 2..100) intervals - 1 else 0
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                horizontal = PrefsHorizontalPadding,
                vertical = PrefsVerticalPadding,
            ),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = item.title,
                    style = MaterialTheme.typography.titleLarge.copy(fontSize = TitleFontSize),
                )
                if (!item.summary.isNullOrBlank()) {
                    Text(
                        text = item.summary.orEmpty(),
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.secondaryItemAlpha(),
                    )
                }
            }
            Pill(
                text = formatSliderValue(value, item.step),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.surfaceContainerHigh,
            )
        }
        Slider(
            value = value,
            onValueChange = {
                val snapped = snapSlider(it, item)
                if (snapped != value) {
                    onChange(snapped)
                    haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                }
            },
            valueRange = item.min..item.max,
            steps = steps,
        )
    }
}

private fun formatSliderValue(value: Float, step: Float): String {
    return if (step >= 1f && value % 1f == 0f) {
        value.roundToInt().toString()
    } else {
        String.format(Locale.US, "%.2f", value).trimEnd('0').trimEnd('.')
    }
}
