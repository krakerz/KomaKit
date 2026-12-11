
package rie_zel.komakit.plugin.api.ipc

import kotlinx.serialization.json.Json

/** The one JSON configuration for the wire; tolerant of fields added by newer API versions. */
val PluginJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
    explicitNulls = false
    classDiscriminator = "type"
}
