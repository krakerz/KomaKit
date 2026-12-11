@file:OptIn(ProvisionalPluginApi::class)

package rie_zel.komakit.plugin.api.ipc

import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.capability.BrowseFeaturePlugin
import rie_zel.komakit.plugin.api.capability.MetadataHook
import rie_zel.komakit.plugin.api.capability.PluginSettingsProvider
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.capability.ReaderOverlayPlugin
import rie_zel.komakit.plugin.api.capability.ReadingSessionHook
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.api.capability.TranslationProvider
import rie_zel.komakit.plugin.api.model.AuthSpec
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.EntryMetadata
import rie_zel.komakit.plugin.api.model.EntrySummary
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.api.model.ReaderAction
import rie_zel.komakit.plugin.api.model.ReadingSessionEvent
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import rie_zel.komakit.plugin.api.model.TrackEntryRef
import rie_zel.komakit.plugin.api.model.TrackProgress
import rie_zel.komakit.plugin.api.model.TrackSearchResult
import rie_zel.komakit.plugin.api.model.TrackStatus
import rie_zel.komakit.plugin.api.model.TranslationRequest
import rie_zel.komakit.plugin.api.model.TranslationResponse

/**
 * Host side of the wire: proxies that implement the capability interfaces over [transport].
 * Only [declared] capabilities get a proxy, the other slots stay null.
 */
fun remoteCapabilities(transport: PluginTransport, declared: Set<Capability>): PluginCapabilities =
    PluginCapabilities(
        readerOverlay = if (Capability.READER_OVERLAY in declared) RemoteReaderOverlay(transport) else null,
        readerAction = if (Capability.READER_ACTION in declared) RemoteReaderAction(transport) else null,
        readingSession = if (Capability.READING_SESSION in declared) RemoteReadingSession(transport) else null,
        tracker = if (Capability.TRACKER in declared) RemoteTracker(transport) else null,
        browseFeature = if (Capability.BROWSE_FEATURE in declared) RemoteBrowseFeature(transport) else null,
        metadata = if (Capability.METADATA in declared) RemoteMetadata(transport) else null,
        settings = if (Capability.SETTINGS in declared) RemoteSettings(transport) else null,
        translation = if (Capability.TRANSLATION in declared) RemoteTranslation(transport) else null,
    )

private suspend inline fun <reified A> PluginTransport.callUnit(method: String, args: A) {
    call(method, PluginJson.encodeToString(args))
}

private suspend inline fun <reified A, reified R> PluginTransport.callFor(method: String, args: A): R =
    PluginJson.decodeFromString<R>(call(method, PluginJson.encodeToString(args)).json)

private class RemoteReaderOverlay(private val transport: PluginTransport) : ReaderOverlayPlugin {
    override suspend fun processPage(page: PageContext, image: PageImage): OverlayResult {
        val wire = transport.call(
            PluginMethods.OVERLAY_PROCESS_PAGE,
            PluginJson.encodeToString(ProcessPageArgs(page)),
            image,
        )
        return PluginJson.decodeFromString<OverlayResult>(wire.json).copy(payload = wire.payload)
    }

    override suspend fun onPagePrefetch(pages: List<PageContext>) =
        transport.callUnit(PluginMethods.OVERLAY_PAGE_PREFETCH, PrefetchArgs(pages))

    override suspend fun onBoxTapped(page: PageContext, box: OverlayBox): OverlayBox? =
        transport.callFor<BoxTappedArgs, NullableResult<OverlayBox>>(
            PluginMethods.OVERLAY_BOX_TAPPED,
            BoxTappedArgs(page, box),
        ).value
}

private class RemoteReaderAction(private val transport: PluginTransport) : ReaderActionPlugin {
    override suspend fun actions(contentType: ContentType): List<ReaderAction> =
        transport.callFor<ActionsArgs, List<ReaderAction>>(PluginMethods.ACTION_LIST, ActionsArgs(contentType))

    override suspend fun onAction(actionId: String, state: Boolean?, session: SessionContext) =
        transport.callUnit(PluginMethods.ACTION_PERFORM, OnActionArgs(actionId, state, session))
}

private class RemoteReadingSession(private val transport: PluginTransport) : ReadingSessionHook {
    override suspend fun onSessionEvent(event: ReadingSessionEvent) =
        transport.callUnit<ReadingSessionEvent>(PluginMethods.SESSION_EVENT, event)
}

private class RemoteTracker(private val transport: PluginTransport) : TrackerPlugin {
    override suspend fun trackerName(): String =
        transport.callFor<Map<String, String>, StringResult>(PluginMethods.TRACKER_NAME, emptyMap()).value

    override suspend fun authSpec(): AuthSpec =
        transport.callFor<Map<String, String>, AuthSpec>(PluginMethods.TRACKER_AUTH_SPEC, emptyMap())

    override suspend fun completeAuth(params: Map<String, String>): Boolean =
        transport.callFor<CompleteAuthArgs, BoolResult>(
            PluginMethods.TRACKER_COMPLETE_AUTH,
            CompleteAuthArgs(params),
        ).value

    override suspend fun logout() = transport.callUnit(PluginMethods.TRACKER_LOGOUT, emptyMap<String, String>())

    override suspend fun search(query: String, contentType: ContentType): List<TrackSearchResult> =
        transport.callFor<SearchArgs, List<TrackSearchResult>>(
            PluginMethods.TRACKER_SEARCH,
            SearchArgs(query, contentType),
        )

    override suspend fun bind(entry: TrackEntryRef, remoteId: String): TrackStatus =
        transport.callFor<BindArgs, TrackStatus>(PluginMethods.TRACKER_BIND, BindArgs(entry, remoteId))

    override suspend fun updateProgress(remoteId: String, progress: TrackProgress): TrackStatus =
        transport.callFor<UpdateProgressArgs, TrackStatus>(
            PluginMethods.TRACKER_UPDATE_PROGRESS,
            UpdateProgressArgs(remoteId, progress),
        )

    override suspend fun getStatus(remoteId: String): TrackStatus? =
        transport.callFor<RemoteIdArgs, NullableResult<TrackStatus>>(
            PluginMethods.TRACKER_GET_STATUS,
            RemoteIdArgs(remoteId),
        ).value
}

private class RemoteBrowseFeature(private val transport: PluginTransport) : BrowseFeaturePlugin {
    override suspend fun isEntryVisible(entry: EntrySummary): Boolean =
        transport.callFor<EntrySummary, BoolResult>(PluginMethods.BROWSE_IS_ENTRY_VISIBLE, entry).value
}

private class RemoteMetadata(private val transport: PluginTransport) : MetadataHook {
    override suspend fun enrich(entry: EntrySummary): EntryMetadata? =
        transport.callFor<EntrySummary, NullableResult<EntryMetadata>>(PluginMethods.METADATA_ENRICH, entry).value
}

private class RemoteSettings(private val transport: PluginTransport) : PluginSettingsProvider {
    override suspend fun settingsSchema(): SettingsSchema =
        transport.callFor<Map<String, String>, SettingsSchema>(PluginMethods.SETTINGS_SCHEMA, emptyMap())

    override suspend fun onSettingsChanged(values: Map<String, SettingValue>) =
        transport.callUnit(PluginMethods.SETTINGS_CHANGED, SettingsChangedArgs(values))
}

private class RemoteTranslation(private val transport: PluginTransport) : TranslationProvider {
    override suspend fun translate(request: TranslationRequest): TranslationResponse =
        transport.callFor<TranslationRequest, TranslationResponse>(PluginMethods.TRANSLATION_TRANSLATE, request)
}
