package eu.kanade.tachiyomi.ui.reader.plugin

import android.graphics.Bitmap
import android.graphics.PointF
import androidx.compose.runtime.Immutable
import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.ReaderAction

@Immutable
data class OverlayPageKey(val pluginId: String, val chapterId: Long, val pageIndex: Int)

/** [mask] and [patch] are decoded from `OverlayResult.payload` by the controller. */
@Immutable
class RenderBox(
    val pluginId: String,
    val pageKey: OverlayPageKey,
    val box: OverlayBox,
    val mask: Bitmap?,
    val patch: Bitmap?,
)

/** The merged state of all overlay plugins for one page. */
sealed interface PageOverlayState {
    data object Hidden : PageOverlayState

    data object Processing : PageOverlayState

    @Immutable
    data class Ready(val boxes: List<RenderBox>, val partial: Boolean = false) : PageOverlayState

    @Immutable
    data class Failed(val message: String) : PageOverlayState
}

/** Maps a normalized (0..1) image point to view coordinates; false when the image is not ready. */
fun interface OverlayMapper {
    fun toView(nx: Float, ny: Float, out: PointF): Boolean
}

@Immutable
data class PluginOverlayBarState(
    val available: Boolean = false,
    val visible: Boolean = true,
    val failedCount: Int = 0,
)

@Immutable
data class ReaderPluginActionUi(val pluginId: String, val action: ReaderAction, val checked: Boolean)

@Immutable
data class PluginBoxDialogState(val box: RenderBox, val busy: Boolean = false, val error: String? = null)
