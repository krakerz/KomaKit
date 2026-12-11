package rie_zel.komakit.plugin.demo

import android.graphics.Bitmap
import android.graphics.Color
import kotlinx.coroutines.delay
import logcat.LogPriority
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.model.BlobRef
import rie_zel.komakit.plugin.api.model.BoxTextStyle
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.NormalizedRect
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.api.model.ReaderAction
import rie_zel.komakit.plugin.api.model.ReaderActionKind
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingOption
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import rie_zel.komakit.plugin.host.BundledPlugin
import tachiyomi.core.common.util.system.logcat
import java.io.ByteArrayOutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.atomic.AtomicReference

/** A fake overlay plugin used to exercise the reader and settings UI; registered on debug builds only. */
class DemoOverlayPlugin : KomaKitPlugin {

    override val descriptor: PluginDescriptor = DESCRIPTOR

    private val values = AtomicReference<Map<String, SettingValue>>(emptyMap())

    override val capabilities = PluginCapabilities(
        readerOverlay = Overlay(),
        readerAction = Actions(),
        settings = Settings(),
    )

    private fun bool(key: String, default: Boolean) = (values.get()[key] as? SettingValue.Bool)?.value ?: default

    private fun string(key: String, default: String) = (values.get()[key] as? SettingValue.Str)?.value ?: default

    private inner class Overlay : ReaderOverlayPlugin {
        override suspend fun processPage(page: PageContext, image: PageImage): OverlayResult {
            delay(PROCESS_DELAY_MS)
            val mask = solidPng(MASK_WIDTH, MASK_HEIGHT, Color.WHITE)
            val boxes = mutableListOf(
                OverlayBox(
                    id = "a",
                    rect = NormalizedRect(0.10f, 0.08f, 0.60f, 0.22f),
                    originalText = "デモ ${page.pageIndex + 1}",
                    translatedText = "Demo page ${page.pageIndex + 1}",
                    mask = BlobRef(0, mask.size),
                ),
            )
            var payload = mask
            if (bool(KEY_SECOND_BOX, false)) {
                val color = when (string(KEY_PATCH_COLOR, "white")) {
                    "yellow" -> Color.YELLOW
                    "blue" -> Color.CYAN
                    else -> Color.WHITE
                }
                val patch = solidPng(PATCH_SIZE, PATCH_SIZE, color)
                boxes += OverlayBox(
                    id = "b",
                    rect = NormalizedRect(0.40f, 0.70f, 0.90f, 0.85f),
                    originalText = "縦書き",
                    translatedText = "Vertical",
                    patch = BlobRef(payload.size.toLong(), patch.size),
                    style = BoxTextStyle(vertical = true),
                )
                payload += patch
            }
            return OverlayResult(boxes, payload)
        }

        override suspend fun onBoxTapped(page: PageContext, box: OverlayBox): OverlayBox {
            val now = SimpleDateFormat("HH:mm:ss", Locale.ROOT).format(Date())
            return box.copy(translatedText = "Re-translated $now")
        }
    }

    private class Actions : ReaderActionPlugin {
        override suspend fun actions(contentType: ContentType) = listOf(
            ReaderAction("demo_boxes", "Demo boxes", icon = "languages", kind = ReaderActionKind.TOGGLE, initialState = true),
            ReaderAction("demo_ping", "Demo ping", icon = "bell", kind = ReaderActionKind.BUTTON),
        )

        override suspend fun onAction(actionId: String, state: Boolean?, session: SessionContext) {
            logcat(LogPriority.INFO) { "Demo plugin action $actionId state=$state chapter=${session.chapterName}" }
        }
    }

    private inner class Settings : PluginSettingsProvider {
        override suspend fun settingsSchema() = SettingsSchema(
            listOf(
                SettingItem.Header("Demo overlay"),
                SettingItem.Toggle(KEY_SECOND_BOX, "Second box", "Adds a patched, vertical box", default = false),
                SettingItem.Text("label", "Label", "A plain text value", default = "demo"),
                SettingItem.Text("api_key", "API key", "Stored but never used", secret = true),
                SettingItem.Choice(
                    KEY_PATCH_COLOR,
                    "Patch colour",
                    options = listOf(
                        SettingOption("white", "White"),
                        SettingOption("yellow", "Yellow"),
                        SettingOption("blue", "Blue"),
                    ),
                    default = "white",
                ),
                SettingItem.Slider("font_scale", "Font scale", min = 0.5f, max = 2f, step = 0.1f, default = 1f),
            ),
        )

        override suspend fun onSettingsChanged(values: Map<String, SettingValue>) {
            this@DemoOverlayPlugin.values.set(values)
        }
    }

    companion object {
        const val ID = "rie_zel.komakit.bundled.demo_overlay"

        private const val KEY_SECOND_BOX = "second_box"
        private const val KEY_PATCH_COLOR = "patch_color"
        private const val PROCESS_DELAY_MS = 300L
        private const val MASK_WIDTH = 64
        private const val MASK_HEIGHT = 32
        private const val PATCH_SIZE = 16

        val DESCRIPTOR = PluginDescriptor(
            id = ID,
            name = "Demo overlay (debug)",
            version = "1",
            description = "Draws fake translation boxes to exercise the reader overlay.",
            capabilities = setOf(Capability.READER_OVERLAY, Capability.READER_ACTION, Capability.SETTINGS),
            contentTypes = setOf(ContentType.MANGA, ContentType.WEBTOON),
            enabledByDefault = true,
        )

        fun bundled() = BundledPlugin(DESCRIPTOR) { DemoOverlayPlugin() }

        private fun solidPng(width: Int, height: Int, color: Int): ByteArray {
            val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            bitmap.eraseColor(color)
            return ByteArrayOutputStream().use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
                bitmap.recycle()
                out.toByteArray()
            }
        }
    }
}
