package eu.kanade.presentation.reader

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.tooling.preview.PreviewLightDark
import androidx.compose.ui.unit.dp
import eu.kanade.presentation.components.AdaptiveSheet
import eu.kanade.presentation.theme.TachiyomiPreviewTheme
import eu.kanade.tachiyomi.ui.reader.plugin.OverlayPageKey
import eu.kanade.tachiyomi.ui.reader.plugin.PluginBoxDialogState
import eu.kanade.tachiyomi.ui.reader.plugin.RenderBox
import rie_zel.komakit.plugin.api.model.NormalizedRect
import rie_zel.komakit.plugin.api.model.OverlayBox
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource

@Composable
fun PluginBoxDialog(
    state: PluginBoxDialogState,
    onDismissRequest: () -> Unit,
    onRetranslate: () -> Unit,
) {
    AdaptiveSheet(onDismissRequest = onDismissRequest) {
        PluginBoxDialogContent(
            state = state,
            onRetranslate = onRetranslate,
        )
    }
}

@Composable
internal fun PluginBoxDialogContent(
    state: PluginBoxDialogState,
    onRetranslate: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val clipboard = LocalClipboardManager.current
    val box = state.box.box

    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(MaterialTheme.padding.medium),
        verticalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
    ) {
        Text(
            text = stringResource(KMR.strings.plugin_box_original),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        SelectionContainer {
            Text(
                text = box.originalText,
                style = MaterialTheme.typography.bodyLarge,
            )
        }

        if (!box.translatedText.isNullOrBlank()) {
            Text(
                text = stringResource(KMR.strings.plugin_box_translation),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = MaterialTheme.padding.extraSmall),
            )
            SelectionContainer {
                Text(
                    text = box.translatedText.orEmpty(),
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
        }

        if (state.error != null) {
            Text(
                text = stringResource(KMR.strings.plugin_box_failed, state.error),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = MaterialTheme.padding.small),
            horizontalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
        ) {
            OutlinedButton(
                onClick = { clipboard.setText(AnnotatedString(box.originalText)) },
                modifier = Modifier.weight(1f),
            ) {
                Text(text = stringResource(KMR.strings.action_copy_text))
            }
            Button(
                onClick = onRetranslate,
                enabled = !state.busy,
                modifier = Modifier.weight(1f),
            ) {
                if (state.busy) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(16.dp),
                        strokeWidth = 2.dp,
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                }
                Text(text = stringResource(KMR.strings.action_retranslate))
            }
        }
    }
}

private fun previewRenderBox(): RenderBox = RenderBox(
    pluginId = "demo",
    pageKey = OverlayPageKey("demo", 1L, 0),
    box = OverlayBox(
        id = "b1",
        rect = NormalizedRect.of(0.1f, 0.1f, 0.6f, 0.3f),
        originalText = "おはよう世界",
        translatedText = "Good morning, world",
    ),
    mask = null,
    patch = null,
)

@PreviewLightDark
@Composable
private fun PluginBoxDialogPreview() {
    TachiyomiPreviewTheme {
        Surface {
            Column {
                PluginBoxDialogContent(
                    state = PluginBoxDialogState(box = previewRenderBox()),
                    onRetranslate = {},
                )
                PluginBoxDialogContent(
                    state = PluginBoxDialogState(box = previewRenderBox(), busy = true),
                    onRetranslate = {},
                )
                PluginBoxDialogContent(
                    state = PluginBoxDialogState(box = previewRenderBox(), error = "Network timeout"),
                    onRetranslate = {},
                )
            }
        }
    }
}
