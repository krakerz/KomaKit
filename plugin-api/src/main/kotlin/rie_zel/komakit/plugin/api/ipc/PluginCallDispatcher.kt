@file:OptIn(ProvisionalPluginApi::class)

package rie_zel.komakit.plugin.api.ipc

import kotlinx.serialization.encodeToString
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.model.EntrySummary
import rie_zel.komakit.plugin.api.model.PageImage
import rie_zel.komakit.plugin.api.model.ReadingSessionEvent
import rie_zel.komakit.plugin.api.model.TranslationRequest

/** Plugin side of the wire: decodes a call, runs it on the matching capability, encodes the result. */
class PluginCallDispatcher(private val plugin: KomaKitPlugin) {

    fun describeJson(): String {
        val descriptor = plugin.descriptor.copy(capabilities = plugin.capabilities.declared())
        return PluginJson.encodeToString(descriptor)
    }

    suspend fun dispatch(method: String, argsJson: String, input: PageImage?): WireResult {
        val caps = plugin.capabilities
        return when (method) {
            PluginMethods.ON_ENABLE -> {
                plugin.onEnable()
                unit()
            }
            PluginMethods.ON_DISABLE -> {
                plugin.onDisable()
                unit()
            }

            PluginMethods.OVERLAY_PROCESS_PAGE -> {
                val overlay = caps.readerOverlay ?: notSupported(method)
                val args = decode<ProcessPageArgs>(argsJson)
                val image = input ?: throw IllegalArgumentException("$method requires an input image")
                val result = overlay.processPage(args.page, image)
                WireResult(PluginJson.encodeToString(result), result.payload)
            }
            PluginMethods.OVERLAY_PAGE_PREFETCH -> {
                val overlay = caps.readerOverlay ?: notSupported(method)
                overlay.onPagePrefetch(decode<PrefetchArgs>(argsJson).pages)
                unit()
            }
            PluginMethods.OVERLAY_BOX_TAPPED -> {
                val overlay = caps.readerOverlay ?: notSupported(method)
                val args = decode<BoxTappedArgs>(argsJson)
                json(NullableResult(overlay.onBoxTapped(args.page, args.box)))
            }

            PluginMethods.ACTION_LIST -> {
                val action = caps.readerAction ?: notSupported(method)
                json(action.actions(decode<ActionsArgs>(argsJson).contentType))
            }
            PluginMethods.ACTION_PERFORM -> {
                val action = caps.readerAction ?: notSupported(method)
                val args = decode<OnActionArgs>(argsJson)
                action.onAction(args.actionId, args.state, args.session)
                unit()
            }

            PluginMethods.SESSION_EVENT -> {
                val hook = caps.readingSession ?: notSupported(method)
                hook.onSessionEvent(decode<ReadingSessionEvent>(argsJson))
                unit()
            }

            PluginMethods.TRACKER_NAME -> {
                val tracker = caps.tracker ?: notSupported(method)
                json(StringResult(tracker.trackerName()))
            }
            PluginMethods.TRACKER_AUTH_SPEC -> {
                val tracker = caps.tracker ?: notSupported(method)
                json(tracker.authSpec())
            }
            PluginMethods.TRACKER_COMPLETE_AUTH -> {
                val tracker = caps.tracker ?: notSupported(method)
                json(BoolResult(tracker.completeAuth(decode<CompleteAuthArgs>(argsJson).params)))
            }
            PluginMethods.TRACKER_LOGOUT -> {
                val tracker = caps.tracker ?: notSupported(method)
                tracker.logout()
                unit()
            }
            PluginMethods.TRACKER_SEARCH -> {
                val tracker = caps.tracker ?: notSupported(method)
                val args = decode<SearchArgs>(argsJson)
                json(tracker.search(args.query, args.contentType))
            }
            PluginMethods.TRACKER_BIND -> {
                val tracker = caps.tracker ?: notSupported(method)
                val args = decode<BindArgs>(argsJson)
                json(tracker.bind(args.entry, args.remoteId))
            }
            PluginMethods.TRACKER_UPDATE_PROGRESS -> {
                val tracker = caps.tracker ?: notSupported(method)
                val args = decode<UpdateProgressArgs>(argsJson)
                json(tracker.updateProgress(args.remoteId, args.progress))
            }
            PluginMethods.TRACKER_GET_STATUS -> {
                val tracker = caps.tracker ?: notSupported(method)
                json(NullableResult(tracker.getStatus(decode<RemoteIdArgs>(argsJson).remoteId)))
            }

            PluginMethods.BROWSE_IS_ENTRY_VISIBLE -> {
                val browse = caps.browseFeature ?: notSupported(method)
                json(BoolResult(browse.isEntryVisible(decode<EntrySummary>(argsJson))))
            }

            PluginMethods.METADATA_ENRICH -> {
                val metadata = caps.metadata ?: notSupported(method)
                json(NullableResult(metadata.enrich(decode<EntrySummary>(argsJson))))
            }

            PluginMethods.SETTINGS_SCHEMA -> {
                val settings = caps.settings ?: notSupported(method)
                json(settings.settingsSchema())
            }
            PluginMethods.SETTINGS_CHANGED -> {
                val settings = caps.settings ?: notSupported(method)
                settings.onSettingsChanged(decode<SettingsChangedArgs>(argsJson).values)
                unit()
            }

            PluginMethods.TRANSLATION_TRANSLATE -> {
                val translation = caps.translation ?: notSupported(method)
                json(translation.translate(decode<TranslationRequest>(argsJson)))
            }

            else -> notSupported(method)
        }
    }

    private fun unit() = WireResult(PluginMethods.EMPTY_JSON)

    private inline fun <reified T> json(value: T) = WireResult(PluginJson.encodeToString(value))

    private inline fun <reified T> decode(argsJson: String): T = PluginJson.decodeFromString<T>(argsJson)

    private fun notSupported(method: String): Nothing = throw PluginException.NotSupported(method)
}
