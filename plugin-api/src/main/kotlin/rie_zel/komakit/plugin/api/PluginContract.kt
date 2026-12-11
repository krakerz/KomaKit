
package rie_zel.komakit.plugin.api

/**
 * Constants shared by KomaKit and external plugin APKs.
 *
 * An external plugin is an APK exposing one exported service that extends
 * [rie_zel.komakit.plugin.api.ipc.KomaKitPluginService]:
 * ```xml
 * <service android:name=".MyPluginService" android:exported="true">
 *     <intent-filter><action android:name="rie_zel.komakit.plugin.BIND" /></intent-filter>
 *     <meta-data android:name="rie_zel.komakit.plugin.API_VERSION" android:value="1" />
 *     <meta-data android:name="rie_zel.komakit.plugin.CAPABILITIES" android:value="reader_overlay,reader_action,settings,translation" />
 *     <meta-data android:name="rie_zel.komakit.plugin.CONTENT_TYPES" android:value="manga,webtoon" />
 * </service>
 * ```
 */
object PluginContract {
    const val API_VERSION = 1
    const val MIN_SUPPORTED_API_VERSION = 1

    const val ACTION_BIND = "rie_zel.komakit.plugin.BIND"

    /** Int. */
    const val META_API_VERSION = "rie_zel.komakit.plugin.API_VERSION"

    /** Comma list of [Capability.wireName]. */
    const val META_CAPABILITIES = "rie_zel.komakit.plugin.CAPABILITIES"

    /** Comma list of content type wire names, defaults to `manga,webtoon`. */
    const val META_CONTENT_TYPES = "rie_zel.komakit.plugin.CONTENT_TYPES"

    /** Optional string. */
    const val META_DESCRIPTION = "rie_zel.komakit.plugin.DESCRIPTION"

    /** Package names (one per build type) allowed to call a plugin service. */
    val HOST_PACKAGES: Set<String> = setOf(
        "rie_zel.komakit",
        "rie_zel.komakit.dev",
        "rie_zel.komakit.beta",
        "rie_zel.komakit.rt",
        "rie_zel.komakit.foss",
        "rie_zel.komakit.benchmark",
    )
}
