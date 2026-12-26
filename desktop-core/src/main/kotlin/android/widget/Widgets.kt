@file:Suppress("unused")

package android.widget

import android.content.Context
import android.graphics.drawable.Drawable
import android.text.Editable
import android.text.SimpleEditable
import android.text.TextWatcher
import android.text.method.MovementMethod
import android.text.method.TransformationMethod
import android.util.Log
import android.view.View
import android.view.ViewGroup

open class TextView(context: Context) : View(context) {
    internal val editable = SimpleEditable()
    private val watchers = ArrayList<TextWatcher>()
    private var hintRef: CharSequence? = null
    private var errorRef: CharSequence? = null
    private var horizontallyScrolling: Boolean = false
    private var inputType: Int = 0
    private var currentTextColor: Int = 0xFF000000.toInt()
    internal var selectionStartPos: Int = 0
    internal var selectionEndPos: Int = 0
    private var transformationMethod: TransformationMethod? = null
    private var movementMethod: MovementMethod? = null

    open fun addTextChangedListener(watcher: TextWatcher) {
        watchers.add(watcher)
    }

    open fun getText(): CharSequence = editable

    open fun setText(text: CharSequence?) {
        val next = text ?: ""
        val oldLen = editable.length
        val newLen = next.length
        val snapshot = watchers.toList()
        for (w in snapshot) {
            w.beforeTextChanged(editable, 0, oldLen, newLen)
        }
        editable.setContent(next)
        for (w in snapshot) {
            w.onTextChanged(editable, 0, oldLen, newLen)
        }
        for (w in snapshot) {
            w.afterTextChanged(editable)
        }
    }

    open fun setHint(hint: CharSequence?) {
        hintRef = hint
    }

    open fun getHint(): CharSequence? = hintRef

    open fun setHorizontallyScrolling(whether: Boolean) {
        horizontallyScrolling = whether
    }

    open fun setInputType(type: Int) {
        inputType = type
    }

    open fun getInputType(): Int = inputType

    open fun getError(): CharSequence? = errorRef

    open fun setError(error: CharSequence?) {
        errorRef = error
    }

    open fun getCurrentTextColor(): Int = currentTextColor

    open fun getSelectionStart(): Int = selectionStartPos

    open fun getSelectionEnd(): Int = selectionEndPos

    open fun setTransformationMethod(method: TransformationMethod?) {
        transformationMethod = method
    }

    open fun setMovementMethod(movement: MovementMethod?) {
        movementMethod = movement
    }
}

open class EditText(context: Context) : TextView(context) {
    override fun getText(): Editable = editable

    open fun selectAll() {
        selectionStartPos = 0
        selectionEndPos = editable.length
    }

    open fun setSelection(index: Int) {
        selectionStartPos = index
        selectionEndPos = index
    }

    open fun setSelection(start: Int, stop: Int) {
        selectionStartPos = start
        selectionEndPos = stop
    }
}

open class Button(context: Context) : TextView(context)

open class Toast(private val context: Context) {
    private var text: CharSequence = ""
    private var duration: Int = LENGTH_SHORT

    open fun show() {
        Log.i("Toast", text.toString())
    }

    companion object {
        const val LENGTH_SHORT = 0
        const val LENGTH_LONG = 1

        @JvmStatic
        fun makeText(context: Context, text: CharSequence, duration: Int): Toast =
            Toast(context).apply {
                this.text = text
                this.duration = duration
            }
    }
}

open class FrameLayout(context: Context) : ViewGroup(context) {
    open class LayoutParams : ViewGroup.MarginLayoutParams {
        @JvmField var gravity: Int = -1

        constructor(width: Int, height: Int) : super(width, height)

        constructor(width: Int, height: Int, gravity: Int) : super(width, height) {
            this.gravity = gravity
        }
    }
}

open class LinearLayout(context: Context) : ViewGroup(context) {
    private var orientationRef: Int = HORIZONTAL

    open fun setOrientation(orientation: Int) {
        orientationRef = orientation
    }

    open fun getOrientation(): Int = orientationRef

    companion object {
        const val HORIZONTAL = 0
        const val VERTICAL = 1
    }
}

open class ImageView(context: Context) : View(context) {
    private var drawableRef: Drawable? = null

    open fun setImageDrawable(drawable: Drawable?) {
        drawableRef = drawable
    }

    open fun getDrawable(): Drawable? = drawableRef
}
