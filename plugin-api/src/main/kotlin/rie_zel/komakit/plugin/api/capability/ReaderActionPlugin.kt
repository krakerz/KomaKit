
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.ReaderAction
import rie_zel.komakit.plugin.api.model.SessionContext

interface ReaderActionPlugin {
    suspend fun actions(contentType: ContentType): List<ReaderAction>

    /** [state] is the new toggle state, null for a button. */
    suspend fun onAction(actionId: String, state: Boolean?, session: SessionContext)
}
