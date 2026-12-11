
package rie_zel.komakit.plugin.api.model

import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient

/** A rectangle in 0..1 of the image size. */
@Serializable
data class NormalizedRect(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
) {
    companion object {
        /** Clamps every edge into 0..1 and orders them. */
        fun of(left: Float, top: Float, right: Float, bottom: Float): NormalizedRect {
            val l = left.coerceIn(0f, 1f)
            val t = top.coerceIn(0f, 1f)
            return NormalizedRect(l, t, right.coerceIn(l, 1f), bottom.coerceIn(t, 1f))
        }
    }
}

/** A byte range inside [OverlayResult.payload]. */
@Serializable
data class BlobRef(
    val offset: Long,
    val length: Int,
    val mimeType: String = "image/png",
)

@Serializable
data class BoxTextStyle(
    val vertical: Boolean = false,
    val fontScale: Float = 1f,
    val textColor: Int? = null,
    val backgroundColor: Int? = null,
)

@Serializable
data class OverlayBox(
    val id: String,
    val rect: NormalizedRect,
    val originalText: String,
    val translatedText: String? = null,
    val mask: BlobRef? = null,
    val patch: BlobRef? = null,
    val patchRect: NormalizedRect? = null,
    val style: BoxTextStyle = BoxTextStyle(),
)

@Serializable
data class OverlayResult(
    val boxes: List<OverlayBox> = emptyList(),
    /** All mask/patch bytes; [BlobRef]s index into it. Sent out-of-band, never as JSON. */
    @Transient val payload: ByteArray? = null,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is OverlayResult) return false
        return boxes == other.boxes && payload.contentEquals(other.payload)
    }

    override fun hashCode(): Int = 31 * boxes.hashCode() + (payload?.contentHashCode() ?: 0)
}
