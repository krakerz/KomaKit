
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable

@Serializable
data class ReaderAction(
    val id: String,
    val title: String,
    /** Lucide icon name; the host maps it. */
    val icon: String? = null,
    val kind: ReaderActionKind = ReaderActionKind.TOGGLE,
    val initialState: Boolean = false,
)

@Serializable
enum class ReaderActionKind { TOGGLE, BUTTON }
