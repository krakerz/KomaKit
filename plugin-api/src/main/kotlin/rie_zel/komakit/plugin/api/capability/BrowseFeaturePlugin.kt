
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.model.EntrySummary

@ProvisionalPluginApi
interface BrowseFeaturePlugin {
    suspend fun isEntryVisible(entry: EntrySummary): Boolean
}
