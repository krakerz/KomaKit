
package rie_zel.komakit.plugin.api

enum class Capability(val wireName: String) {
    READER_OVERLAY("reader_overlay"),
    READER_ACTION("reader_action"),
    READING_SESSION("reading_session"),
    TRACKER("tracker"),
    BROWSE_FEATURE("browse_feature"),
    METADATA("metadata"),
    SETTINGS("settings"),
    TRANSLATION("translation"),
    ;

    companion object {
        fun fromWire(name: String): Capability? = entries.firstOrNull { it.wireName == name }
    }
}
