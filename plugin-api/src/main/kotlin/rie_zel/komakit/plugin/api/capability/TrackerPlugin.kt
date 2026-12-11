
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.model.AuthSpec
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.TrackEntryRef
import rie_zel.komakit.plugin.api.model.TrackProgress
import rie_zel.komakit.plugin.api.model.TrackSearchResult
import rie_zel.komakit.plugin.api.model.TrackStatus

@ProvisionalPluginApi
interface TrackerPlugin {
    suspend fun trackerName(): String

    suspend fun authSpec(): AuthSpec

    suspend fun completeAuth(params: Map<String, String>): Boolean

    suspend fun logout()

    suspend fun search(query: String, contentType: ContentType): List<TrackSearchResult>

    suspend fun bind(entry: TrackEntryRef, remoteId: String): TrackStatus

    suspend fun updateProgress(remoteId: String, progress: TrackProgress): TrackStatus

    suspend fun getStatus(remoteId: String): TrackStatus?
}
