
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class ContentType(val wireName: String) {
    @SerialName("manga")
    MANGA("manga"),

    @SerialName("webtoon")
    WEBTOON("webtoon"),

    @SerialName("novel")
    NOVEL("novel"),
    ;

    companion object {
        fun fromWire(name: String): ContentType? = entries.firstOrNull { it.wireName == name }
    }
}
