package eu.kanade.presentation.more.settings.screen.plugins

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.tooling.preview.PreviewLightDark
import eu.kanade.presentation.theme.TachiyomiPreviewTheme
import kotlinx.collections.immutable.persistentListOf
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.host.PluginStatus
import rie_zel.komakit.plugin.host.TrustState
import rie_zel.komakit.ui.icons.lucide.LucideIcons
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource

@Composable
fun PluginTrustDialog(
    row: PluginRowUi,
    onConfirm: () -> Unit,
    onDismissRequest: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismissRequest,
        icon = {
            Icon(
                imageVector = LucideIcons.ShieldCheck,
                contentDescription = null,
            )
        },
        title = {
            Text(text = stringResource(KMR.strings.plugin_trust_title))
        },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(MaterialTheme.padding.small),
            ) {
                Text(
                    text = "${row.name} (${row.version})",
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(
                    text = stringResource(KMR.strings.plugin_trust_message),
                    style = MaterialTheme.typography.bodyMedium,
                )

                if (!row.packageName.isNullOrBlank()) {
                    Column {
                        Text(
                            text = stringResource(KMR.strings.plugin_trust_package),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        SelectionContainer {
                            Text(
                                text = row.packageName,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }

                if (!row.signerFingerprint.isNullOrBlank()) {
                    Column {
                        Text(
                            text = stringResource(KMR.strings.plugin_trust_signer),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        SelectionContainer {
                            Text(
                                text = row.signerFingerprint,
                                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                            )
                        }
                    }
                }

                if (row.capabilities.isNotEmpty()) {
                    Column(verticalArrangement = Arrangement.spacedBy(MaterialTheme.padding.extraSmall)) {
                        Text(
                            text = stringResource(KMR.strings.plugin_trust_capabilities),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        row.capabilities.forEach { capability ->
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(MaterialTheme.padding.extraSmall),
                            ) {
                                Text(
                                    text = "• ${capabilityLabel(capability)}",
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(text = stringResource(KMR.strings.action_trust))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismissRequest) {
                Text(text = stringResource(MR.strings.action_cancel))
            }
        },
    )
}

@Composable
fun PluginRevokeTrustDialog(
    row: PluginRowUi,
    onConfirm: () -> Unit,
    onDismissRequest: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismissRequest,
        title = {
            Text(text = stringResource(KMR.strings.action_revoke_trust))
        },
        text = {
            Text(text = stringResource(KMR.strings.plugin_revoke_trust_message, row.name))
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(text = stringResource(KMR.strings.action_revoke_trust))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismissRequest) {
                Text(text = stringResource(MR.strings.action_cancel))
            }
        },
    )
}

@Composable
private fun capabilityLabel(capability: Capability): String = when (capability) {
    Capability.READER_OVERLAY -> stringResource(KMR.strings.plugin_capability_reader_overlay)
    Capability.READER_ACTION -> stringResource(KMR.strings.plugin_capability_reader_action)
    Capability.READING_SESSION -> stringResource(KMR.strings.plugin_capability_reading_session)
    Capability.TRACKER -> stringResource(KMR.strings.plugin_capability_tracker)
    Capability.BROWSE_FEATURE -> stringResource(KMR.strings.plugin_capability_browse_feature)
    Capability.METADATA -> stringResource(KMR.strings.plugin_capability_metadata)
    Capability.SETTINGS -> stringResource(KMR.strings.plugin_capability_settings)
    Capability.TRANSLATION -> stringResource(KMR.strings.plugin_capability_translation)
    Capability.READER_RENDER -> stringResource(KMR.strings.plugin_capability_reader_render)
    Capability.NOVEL_READER -> stringResource(KMR.strings.plugin_capability_novel_reader)
}

@PreviewLightDark
@Composable
private fun PluginTrustDialogPreview() {
    TachiyomiPreviewTheme {
        PluginTrustDialog(
            row = PluginRowUi(
                id = "ext.fukidashi",
                name = "Fukidashi Translator",
                version = "1.0.0",
                description = "Live speech-bubble translation overlay",
                origin = PluginOriginUi.EXTERNAL,
                enabled = false,
                trust = TrustState.UNTRUSTED,
                status = PluginStatus.Ready,
                isActive = false,
                hasSettings = true,
                capabilities = persistentListOf(
                    Capability.READER_OVERLAY,
                    Capability.READER_ACTION,
                    Capability.SETTINGS,
                ),
                packageName = "rie_zel.fukidashi",
                signerFingerprint = "AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89",
            ),
            onConfirm = {},
            onDismissRequest = {},
        )
    }
}
