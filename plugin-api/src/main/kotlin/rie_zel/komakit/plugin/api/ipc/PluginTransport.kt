
package rie_zel.komakit.plugin.api.ipc

import rie_zel.komakit.plugin.api.model.PageImage

class WireResult(val json: String, val payload: ByteArray? = null)

/** The seam between host-side proxies and a plugin: a binder in production, a dispatcher in tests. */
interface PluginTransport {
    suspend fun call(method: String, argsJson: String, input: PageImage? = null): WireResult
}
