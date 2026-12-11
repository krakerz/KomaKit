
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.model.EntryMetadata
import rie_zel.komakit.plugin.api.model.EntrySummary

@ProvisionalPluginApi
interface MetadataHook {
    suspend fun enrich(entry: EntrySummary): EntryMetadata?
}
