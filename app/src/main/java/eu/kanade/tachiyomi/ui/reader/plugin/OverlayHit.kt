package eu.kanade.tachiyomi.ui.reader.plugin

import android.graphics.Matrix
import android.view.View
import android.view.ViewGroup
import eu.kanade.tachiyomi.ui.reader.viewer.ReaderPageImageView

/**
 * The plugin overlay box under ([x], [y]), given in this view's own coordinates (as a view's
 * touch events are). Walks down to the visible [ReaderPageImageView]s, mapping the point like
 * a touch dispatch (scroll offset, position, inverse matrix).
 */
fun View.findPluginOverlayHit(x: Float, y: Float): RenderBox? {
    if (this is ReaderPageImageView) return pluginOverlayHit(x, y)
    if (this !is ViewGroup) return null
    val point = FloatArray(2)
    for (i in childCount - 1 downTo 0) {
        val child = getChildAt(i)
        if (child.visibility != View.VISIBLE) continue
        point[0] = x + scrollX - child.left
        point[1] = y + scrollY - child.top
        if (!child.matrix.isIdentity) {
            val inverse = Matrix()
            if (!child.matrix.invert(inverse)) continue
            inverse.mapPoints(point)
        }
        if (point[0] < 0f || point[1] < 0f || point[0] > child.width || point[1] > child.height) continue
        child.findPluginOverlayHit(point[0], point[1])?.let { return it }
    }
    return null
}
