
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
sealed interface SettingItem {
    val key: String
    val title: String
    val summary: String?

    @Serializable
    @SerialName("toggle")
    data class Toggle(
        override val key: String,
        override val title: String,
        override val summary: String? = null,
        val default: Boolean,
    ) : SettingItem

    @Serializable
    @SerialName("text")
    data class Text(
        override val key: String,
        override val title: String,
        override val summary: String? = null,
        val default: String = "",
        val secret: Boolean = false,
    ) : SettingItem

    @Serializable
    @SerialName("choice")
    data class Choice(
        override val key: String,
        override val title: String,
        override val summary: String? = null,
        val options: List<SettingOption>,
        val default: String,
    ) : SettingItem

    @Serializable
    @SerialName("slider")
    data class Slider(
        override val key: String,
        override val title: String,
        override val summary: String? = null,
        val min: Float,
        val max: Float,
        val step: Float,
        val default: Float,
    ) : SettingItem

    /** A section heading; [key] is unused. */
    @Serializable
    @SerialName("header")
    data class Header(
        override val title: String,
        override val summary: String? = null,
        override val key: String = "",
    ) : SettingItem
}

@Serializable
data class SettingOption(val value: String, val label: String)

@Serializable
data class SettingsSchema(val items: List<SettingItem> = emptyList())

@Serializable
sealed interface SettingValue {
    @Serializable
    @SerialName("bool")
    data class Bool(val value: Boolean) : SettingValue

    @Serializable
    @SerialName("str")
    data class Str(val value: String) : SettingValue

    @Serializable
    @SerialName("num")
    data class Num(val value: Double) : SettingValue
}
