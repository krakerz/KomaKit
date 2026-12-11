@file:OptIn(ProvisionalPluginApi::class)

package rie_zel.komakit.plugin.api.ipc

import io.kotest.assertions.throwables.shouldThrow
import io.kotest.matchers.shouldBe
import io.kotest.matchers.types.shouldBeInstanceOf
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.capability.BrowseFeaturePlugin
import rie_zel.komakit.plugin.api.capability.MetadataHook
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.capability.ReadingSessionHook
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.api.capability.TranslationProvider
import rie_zel.komakit.plugin.api.model.AuthKind
import rie_zel.komakit.plugin.api.model.AuthSpec
import rie_zel.komakit.plugin.api.model.BlobRef
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.EntryMetadata
import rie_zel.komakit.plugin.api.model.EntrySummary
import rie_zel.komakit.plugin.api.model.NormalizedRect
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.api.model.ReaderAction
import rie_zel.komakit.plugin.api.model.ReadingSessionEvent
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingOption
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import rie_zel.komakit.plugin.api.model.TrackEntryRef
import rie_zel.komakit.plugin.api.model.TrackProgress
import rie_zel.komakit.plugin.api.model.TrackSearchResult
import rie_zel.komakit.plugin.api.model.TrackStatus
import rie_zel.komakit.plugin.api.model.TranslationRequest
import rie_zel.komakit.plugin.api.model.TranslationResponse
import java.io.ByteArrayInputStream
import java.io.InputStream

class RoundTripTest {

    private val page = PageContext(ContentType.MANGA, mangaId = 1, chapterId = 2, sourceId = 3, pageIndex = 4)
    private val session = SessionContext(ContentType.WEBTOON, 1, 2, 3, "Title", "Ch. 5", chapterNumber = 5.0)
    private val plugin = FakePlugin()
    private val dispatcher = PluginCallDispatcher(plugin)
    private val transport = object : PluginTransport {
        override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult =
            dispatcher.dispatch(method, argsJson, input)
    }
    private val remote = remoteCapabilities(transport, Capability.entries.toSet())

    @Test
    fun `processPage keeps boxes, blob refs and payload bytes`() = runTest {
        val image = object : PageImage {
            override val mimeType = "image/png"
            override fun open(): InputStream = ByteArrayInputStream(byteArrayOf(9, 9, 9))
        }

        val result = remote.readerOverlay!!.processPage(page, image)

        result shouldBe plugin.overlayResult
        result.payload!!.toList() shouldBe listOf<Byte>(1, 2, 3, 4)
        result.boxes.single().mask shouldBe BlobRef(0, 2)
        plugin.lastImageBytes.toList() shouldBe listOf<Byte>(9, 9, 9)
    }

    @Test
    fun `processPage without payload gives null payload`() = runTest {
        plugin.overlayResult = OverlayResult(boxes = emptyList(), payload = null)
        val image = object : PageImage {
            override val mimeType: String? = null
            override fun open(): InputStream = ByteArrayInputStream(ByteArray(0))
        }

        remote.readerOverlay!!.processPage(page, image).payload shouldBe null
    }

    @Test
    fun `translate preserves order`() = runTest {
        val response = remote.translation!!.translate(
            TranslationRequest(listOf("a", "b", "c"), targetLanguage = "en", contentType = ContentType.MANGA),
        )

        response.texts shouldBe listOf("a!", "b!", "c!")
        response.detectedSourceLanguage shouldBe "ja"
    }

    @Test
    fun `session event sealed type survives`() = runTest {
        val event = ReadingSessionEvent.PageChanged(session, pageIndex = 7, pageCount = 20)

        remote.readingSession!!.onSessionEvent(event)

        plugin.lastEvent shouldBe event
    }

    @Test
    fun `settings schema with every item subtype survives`() = runTest {
        val schema = remote.settings!!.settingsSchema()

        schema shouldBe plugin.schema
        schema.items.map { it::class } shouldBe listOf(
            SettingItem.Header::class,
            SettingItem.Toggle::class,
            SettingItem.Text::class,
            SettingItem.Choice::class,
            SettingItem.Slider::class,
        )
    }

    @Test
    fun `setting values of every type survive`() = runTest {
        val values = mapOf(
            "a" to SettingValue.Bool(true),
            "b" to SettingValue.Str("x"),
            "c" to SettingValue.Num(1.5),
        )

        remote.settings!!.onSettingsChanged(values)

        plugin.lastValues shouldBe values
    }

    @Test
    fun `nullable results and actions round trip`() = runTest {
        remote.readerOverlay!!.onBoxTapped(page, plugin.overlayResult.boxes.single()) shouldBe null
        remote.tracker!!.getStatus("none") shouldBe null
        remote.tracker.getStatus("x") shouldBe TrackStatus("x", "reading", 3.0)
        remote.metadata!!.enrich(entry()) shouldBe EntryMetadata(tags = listOf("t"))
        remote.browseFeature!!.isEntryVisible(entry()) shouldBe false
        remote.readerAction!!.actions(ContentType.MANGA) shouldBe plugin.actions
        remote.tracker.search("q", ContentType.MANGA) shouldBe listOf(TrackSearchResult("1", "q"))
        remote.tracker.authSpec() shouldBe AuthSpec(AuthKind.OAUTH, "https://example.org")
        remote.tracker.trackerName() shouldBe "Fake"
    }

    @Test
    fun `unknown json keys are ignored`() = runTest {
        val json = """{"texts":["a"],"targetLanguage":"en","contentType":"manga","fromTheFuture":{"x":1}}"""

        val result = dispatcher.dispatch(PluginMethods.TRANSLATION_TRANSLATE, json, null)

        PluginJson.decodeFromString<TranslationResponse>(result.json).texts shouldBe listOf("a!")
    }

    @Test
    fun `undeclared capability has a null slot`() {
        val caps = remoteCapabilities(transport, setOf(Capability.TRANSLATION))

        caps.translation.shouldBeInstanceOf<TranslationProvider>()
        caps.readerOverlay shouldBe null
        caps.tracker shouldBe null
        caps.declared() shouldBe setOf(Capability.TRANSLATION)
    }

    @Test
    fun `dispatcher throws NotSupported for a missing slot or unknown method`() = runTest {
        val empty = PluginCallDispatcher(object : KomaKitPlugin {
            override val descriptor = PluginDescriptor("e", "Empty")
            override val capabilities = PluginCapabilities()
        })

        shouldThrow<PluginException.NotSupported> {
            empty.dispatch(PluginMethods.TRANSLATION_TRANSLATE, "{}", null)
        }
        shouldThrow<PluginException.NotSupported> { empty.dispatch("nope.nothing", "{}", null) }
    }

    @Test
    fun `describeJson forces declared capabilities`() {
        val descriptor = PluginJson.decodeFromString<PluginDescriptor>(dispatcher.describeJson())

        descriptor.id shouldBe "fake"
        descriptor.capabilities shouldBe Capability.entries.toSet()
    }

    @Test
    fun `normalized rect of clamps`() {
        NormalizedRect.of(-1f, 0.5f, 2f, 0.2f) shouldBe NormalizedRect(0f, 0.5f, 1f, 0.5f)
    }

    private fun entry() = EntrySummary(sourceId = 1, url = "/a", title = "A", contentType = ContentType.MANGA)

    private class FakePlugin : KomaKitPlugin {
        var lastEvent: ReadingSessionEvent? = null
        var lastValues: Map<String, SettingValue> = emptyMap()
        var lastImageBytes: ByteArray = ByteArray(0)

        var overlayResult = OverlayResult(
            boxes = listOf(
                OverlayBox(
                    id = "b1",
                    rect = NormalizedRect(0.1f, 0.1f, 0.5f, 0.5f),
                    originalText = "orig",
                    translatedText = "tr",
                    mask = BlobRef(0, 2),
                    patch = BlobRef(2, 2, "image/webp"),
                    patchRect = NormalizedRect(0f, 0f, 1f, 1f),
                ),
            ),
            payload = byteArrayOf(1, 2, 3, 4),
        )

        val actions = listOf(ReaderAction("a1", "Toggle", icon = "languages", initialState = true))

        val schema = SettingsSchema(
            listOf(
                SettingItem.Header(title = "Section"),
                SettingItem.Toggle("t", "Toggle", default = true),
                SettingItem.Text("s", "Text", default = "d", secret = true),
                SettingItem.Choice("c", "Choice", options = listOf(SettingOption("v", "V")), default = "v"),
                SettingItem.Slider("sl", "Slider", min = 0f, max = 1f, step = 0.1f, default = 0.5f),
            ),
        )

        override val descriptor = PluginDescriptor(id = "fake", name = "Fake")

        override val capabilities = PluginCapabilities(
            readerOverlay = object : ReaderOverlayPlugin {
                override suspend fun processPage(page: PageContext, image: PageImage): OverlayResult {
                    lastImageBytes = image.open().use { it.readBytes() }
                    return overlayResult
                }
            },
            readerAction = object : ReaderActionPlugin {
                override suspend fun actions(contentType: ContentType) = actions

                override suspend fun onAction(actionId: String, state: Boolean?, session: SessionContext) {}
            },
            readingSession = object : ReadingSessionHook {
                override suspend fun onSessionEvent(event: ReadingSessionEvent) {
                    lastEvent = event
                }
            },
            tracker = object : TrackerPlugin {
                override suspend fun trackerName() = "Fake"

                override suspend fun authSpec() = AuthSpec(AuthKind.OAUTH, "https://example.org")

                override suspend fun completeAuth(params: Map<String, String>) = params.isNotEmpty()

                override suspend fun logout() {}

                override suspend fun search(query: String, contentType: ContentType) =
                    listOf(TrackSearchResult("1", query))

                override suspend fun bind(entry: TrackEntryRef, remoteId: String) =
                    TrackStatus(remoteId, "reading", 0.0)

                override suspend fun updateProgress(remoteId: String, progress: TrackProgress) =
                    TrackStatus(remoteId, "reading", progress.progress)

                override suspend fun getStatus(remoteId: String) =
                    if (remoteId == "none") null else TrackStatus(remoteId, "reading", 3.0)
            },
            browseFeature = object : BrowseFeaturePlugin {
                override suspend fun isEntryVisible(entry: EntrySummary) = false
            },
            metadata = object : MetadataHook {
                override suspend fun enrich(entry: EntrySummary) = EntryMetadata(tags = listOf("t"))
            },
            settings = object : PluginSettingsProvider {
                override suspend fun settingsSchema() = schema

                override suspend fun onSettingsChanged(values: Map<String, SettingValue>) {
                    lastValues = values
                }
            },
            translation = object : TranslationProvider {
                override suspend fun translate(request: TranslationRequest) =
                    TranslationResponse(request.texts.map { "$it!" }, detectedSourceLanguage = "ja")
            },
        )
    }
}
