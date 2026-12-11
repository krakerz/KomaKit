
package rie_zel.komakit.plugin.api.ipc

import kotlinx.serialization.Serializable
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.TrackEntryRef
import rie_zel.komakit.plugin.api.model.TrackProgress

/**
 * Method names are `<capability wire name>.<method>`. Single-argument methods send the model itself,
 * multi-argument ones one of the `*Args` wrappers below, no-argument ones `"{}"`.
 */
object PluginMethods {
    const val ON_ENABLE = "plugin.onEnable"
    const val ON_DISABLE = "plugin.onDisable"

    const val OVERLAY_PROCESS_PAGE = "reader_overlay.processPage"
    const val OVERLAY_PAGE_PREFETCH = "reader_overlay.onPagePrefetch"
    const val OVERLAY_BOX_TAPPED = "reader_overlay.onBoxTapped"

    const val ACTION_LIST = "reader_action.actions"
    const val ACTION_PERFORM = "reader_action.onAction"

    const val SESSION_EVENT = "reading_session.onSessionEvent"

    const val TRACKER_NAME = "tracker.trackerName"
    const val TRACKER_AUTH_SPEC = "tracker.authSpec"
    const val TRACKER_COMPLETE_AUTH = "tracker.completeAuth"
    const val TRACKER_LOGOUT = "tracker.logout"
    const val TRACKER_SEARCH = "tracker.search"
    const val TRACKER_BIND = "tracker.bind"
    const val TRACKER_UPDATE_PROGRESS = "tracker.updateProgress"
    const val TRACKER_GET_STATUS = "tracker.getStatus"

    const val BROWSE_IS_ENTRY_VISIBLE = "browse_feature.isEntryVisible"

    const val METADATA_ENRICH = "metadata.enrich"

    const val SETTINGS_SCHEMA = "settings.settingsSchema"
    const val SETTINGS_CHANGED = "settings.onSettingsChanged"

    const val TRANSLATION_TRANSLATE = "translation.translate"

    const val EMPTY_JSON = "{}"
}

object PluginErrors {
    const val NOT_SUPPORTED = 1
    const val INTERNAL = 2
    const val BAD_ARGS = 3
    const val CANCELLED = 4
    const val FORBIDDEN = 5
}

@Serializable
data class ProcessPageArgs(val page: PageContext)

@Serializable
data class PrefetchArgs(val pages: List<PageContext>)

@Serializable
data class BoxTappedArgs(val page: PageContext, val box: OverlayBox)

@Serializable
data class ActionsArgs(val contentType: ContentType)

@Serializable
data class OnActionArgs(val actionId: String, val state: Boolean? = null, val session: SessionContext)

@Serializable
data class CompleteAuthArgs(val params: Map<String, String>)

@Serializable
data class SearchArgs(val query: String, val contentType: ContentType)

@Serializable
data class BindArgs(val entry: TrackEntryRef, val remoteId: String)

@Serializable
data class UpdateProgressArgs(val remoteId: String, val progress: TrackProgress)

@Serializable
data class RemoteIdArgs(val remoteId: String)

@Serializable
data class SettingsChangedArgs(val values: Map<String, SettingValue>)

/** Wraps a nullable result so "no value" survives `explicitNulls = false`. */
@Serializable
data class NullableResult<T>(val value: T? = null)

@Serializable
data class StringResult(val value: String)

@Serializable
data class BoolResult(val value: Boolean)
