
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.model.ReadingSessionEvent

interface ReadingSessionHook {
    suspend fun onSessionEvent(event: ReadingSessionEvent)
}
