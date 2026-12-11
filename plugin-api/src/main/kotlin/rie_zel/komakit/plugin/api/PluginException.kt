
package rie_zel.komakit.plugin.api

sealed class PluginException(message: String?, cause: Throwable? = null) : Exception(message, cause) {
    class Disconnected(cause: Throwable? = null) : PluginException("Plugin disconnected", cause)

    class Timeout(val method: String) : PluginException("Plugin call timed out: $method")

    class Remote(val code: Int, message: String?) : PluginException(message)

    class Incompatible(val reason: String) : PluginException(reason)

    class NotSupported(val method: String) : PluginException("Not supported by plugin: $method")
}
