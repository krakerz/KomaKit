package rie_zel.komakit.plugin.host

import rie_zel.komakit.plugin.api.PluginDescriptor

data class PluginEntry(
    val descriptor: PluginDescriptor,
    val origin: PluginOrigin,
    val enabled: Boolean,
    val trust: TrustState,
    val status: PluginStatus,
) {
    val id: String get() = descriptor.id

    val isActive: Boolean get() = enabled && trust != TrustState.UNTRUSTED && status == PluginStatus.Ready
}

sealed interface PluginOrigin {
    data object Bundled : PluginOrigin

    data class External(
        val packageName: String,
        val serviceClass: String,
        val versionCode: Long,
        val signatureSha256: String?,
    ) : PluginOrigin
}

enum class TrustState { NOT_REQUIRED, TRUSTED, UNTRUSTED }

sealed interface PluginStatus {
    data object Ready : PluginStatus

    data class Incompatible(val reason: String) : PluginStatus

    data class Error(val message: String) : PluginStatus
}
