@file:Suppress("unused")

package android.view

import android.content.Context
import android.content.res.Resources
import android.graphics.Canvas
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper

interface ViewParent

interface ViewManager {
    fun addView(view: View, params: ViewGroup.LayoutParams)
    fun updateViewLayout(view: View, params: ViewGroup.LayoutParams)
    fun removeView(view: View)
}

open class Display

open class Surface

open class MotionEvent {
    private data class PointerSnapshot(
        val id: Int,
        val toolType: Int,
        val x: Float,
        val y: Float,
        val pressure: Float,
        val size: Float,
    )

    private var downTime: Long = 0L
    private var eventTime: Long = 0L
    private var action: Int = 0
    private var pointers: List<PointerSnapshot> = emptyList()

    open class PointerProperties {
        @JvmField var id: Int = 0

        @JvmField var toolType: Int = 0
    }

    open class PointerCoords {
        @JvmField var orientation: Float = 0f

        @JvmField var pressure: Float = 0f

        @JvmField var size: Float = 0f

        @JvmField var toolMajor: Float = 0f

        @JvmField var toolMinor: Float = 0f

        @JvmField var touchMajor: Float = 0f

        @JvmField var touchMinor: Float = 0f

        @JvmField var x: Float = 0f

        @JvmField var y: Float = 0f
    }

    open fun getAction(): Int = action

    open fun getActionMasked(): Int = action and ACTION_MASK

    open fun getDownTime(): Long = downTime

    open fun getEventTime(): Long = eventTime

    open fun getPointerCount(): Int = pointers.size

    open fun getPointerId(pointerIndex: Int): Int = pointers.getOrNull(pointerIndex)?.id ?: 0

    open fun getX(): Float = getX(0)

    open fun getY(): Float = getY(0)

    open fun getX(pointerIndex: Int): Float = pointers.getOrNull(pointerIndex)?.x ?: 0f

    open fun getY(pointerIndex: Int): Float = pointers.getOrNull(pointerIndex)?.y ?: 0f

    open fun getPressure(): Float = getPressure(0)

    open fun getPressure(pointerIndex: Int): Float = pointers.getOrNull(pointerIndex)?.pressure ?: 0f

    open fun recycle() {}

    companion object {
        const val ACTION_MASK = 0xff
        const val ACTION_DOWN = 0
        const val ACTION_UP = 1
        const val ACTION_MOVE = 2
        const val ACTION_CANCEL = 3
        const val ACTION_POINTER_DOWN = 5
        const val ACTION_POINTER_UP = 6
        const val TOOL_TYPE_UNKNOWN = 0
        const val TOOL_TYPE_FINGER = 1

        @JvmStatic
        fun obtain(
            downTime: Long,
            eventTime: Long,
            action: Int,
            x: Float,
            y: Float,
            metaState: Int,
        ): MotionEvent = MotionEvent().also { event ->
            event.downTime = downTime
            event.eventTime = eventTime
            event.action = action
            event.pointers = listOf(
                PointerSnapshot(
                    id = 0,
                    toolType = TOOL_TYPE_UNKNOWN,
                    x = x,
                    y = y,
                    pressure = 1f,
                    size = 1f,
                ),
            )
        }

        @JvmStatic
        fun obtain(
            downTime: Long,
            eventTime: Long,
            action: Int,
            pointerCount: Int,
            pointerProperties: Array<PointerProperties>,
            pointerCoords: Array<PointerCoords>,
            metaState: Int,
            buttonState: Int,
            xPrecision: Float,
            yPrecision: Float,
            deviceId: Int,
            edgeFlags: Int,
            source: Int,
            flags: Int,
        ): MotionEvent = MotionEvent().also { event ->
            event.downTime = downTime
            event.eventTime = eventTime
            event.action = action
            val count = pointerCount.coerceIn(0, minOf(pointerProperties.size, pointerCoords.size))
            event.pointers = List(count) { i ->
                val prop = pointerProperties[i]
                val coord = pointerCoords[i]
                PointerSnapshot(
                    id = prop.id,
                    toolType = prop.toolType,
                    x = coord.x,
                    y = coord.y,
                    pressure = coord.pressure,
                    size = coord.size,
                )
            }
        }
    }
}

open class View(private val contextRef: Context) {
    private var idRef: Int = NO_ID
    private var enabledFlag: Boolean = true
    internal var parentRef: ViewParent? = null
    private var layoutParamsRef: ViewGroup.LayoutParams? = null
    private var left: Int = 0
    private var top: Int = 0
    private var right: Int = 0
    private var bottom: Int = 0
    private var measuredWidth: Int = 0
    private var measuredHeight: Int = 0
    private var paddingLeft: Int = 0
    private var paddingTop: Int = 0
    private var paddingRight: Int = 0
    private var paddingBottom: Int = 0
    private var paddingStart: Int = 0
    private var paddingEnd: Int = 0
    private var translationX: Float = 0f
    private var translationY: Float = 0f
    private var importantForAccessibility: Int = 0
    private var contentDescriptionRef: CharSequence? = null
    private var onClickListener: OnClickListener? = null
    private var horizontalScrollBarEnabled: Boolean = false
    private var verticalScrollBarEnabled: Boolean = false
    private var scrollX: Int = 0
    private var scrollY: Int = 0

    open fun getId(): Int = idRef

    open fun setId(id: Int) {
        idRef = id
    }

    open fun setEnabled(enabled: Boolean) {
        enabledFlag = enabled
    }

    open fun isEnabled(): Boolean = enabledFlag

    open fun findViewById(id: Int): View? = if (id != NO_ID && idRef == id) this else null

    open fun getRootView(): View {
        var current: View = this
        while (true) {
            val p = current.parentRef
            if (p is View) {
                current = p
            } else {
                return current
            }
        }
    }

    open fun post(action: Runnable): Boolean = Handler(Looper.getMainLooper()).post(action)

    open fun getParent(): ViewParent? = parentRef

    open fun layout(l: Int, t: Int, r: Int, b: Int) {
        left = l
        top = t
        right = r
        bottom = b
    }

    open fun measure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        measuredWidth = MeasureSpec.getSize(widthMeasureSpec)
        measuredHeight = MeasureSpec.getSize(heightMeasureSpec)
    }

    open fun getWidth(): Int = right - left

    open fun getHeight(): Int = bottom - top

    open fun getMeasuredWidth(): Int = measuredWidth

    open fun getMeasuredHeight(): Int = measuredHeight

    open fun setImportantForAccessibility(mode: Int) {
        importantForAccessibility = mode
    }

    open fun setTranslationX(translationX: Float) {
        this.translationX = translationX
    }

    open fun setTranslationY(translationY: Float) {
        this.translationY = translationY
    }

    open fun setPadding(left: Int, top: Int, right: Int, bottom: Int) {
        paddingLeft = left
        paddingTop = top
        paddingRight = right
        paddingBottom = bottom
        paddingStart = left
        paddingEnd = right
    }

    open fun setPaddingRelative(start: Int, top: Int, end: Int, bottom: Int) {
        paddingStart = start
        paddingTop = top
        paddingEnd = end
        paddingBottom = bottom
        paddingLeft = start
        paddingRight = end
    }

    open fun getPaddingTop(): Int = paddingTop

    open fun getPaddingBottom(): Int = paddingBottom

    open fun getPaddingStart(): Int = paddingStart

    open fun getPaddingEnd(): Int = paddingEnd

    open fun setOnClickListener(l: OnClickListener?) {
        onClickListener = l
    }

    open fun performClick(): Boolean {
        val listener = onClickListener ?: return false
        listener.onClick(this)
        return true
    }

    open fun setContentDescription(contentDescription: CharSequence?) {
        contentDescriptionRef = contentDescription
    }

    open fun getContentDescription(): CharSequence? = contentDescriptionRef

    open fun dispatchTouchEvent(event: MotionEvent): Boolean = false

    open fun draw(canvas: Canvas) {}

    open fun getScrollX(): Int = scrollX

    open fun getScrollY(): Int = scrollY

    open fun scrollTo(x: Int, y: Int) {
        scrollX = x
        scrollY = y
    }

    open fun scrollBy(x: Int, y: Int) {
        scrollTo(scrollX + x, scrollY + y)
    }

    open fun getContext(): Context = contextRef

    open fun getResources(): Resources = contextRef.getResources()

    open fun invalidate() {}

    open fun setHorizontalScrollBarEnabled(horizontalScrollBarEnabled: Boolean) {
        this.horizontalScrollBarEnabled = horizontalScrollBarEnabled
    }

    open fun setVerticalScrollBarEnabled(verticalScrollBarEnabled: Boolean) {
        this.verticalScrollBarEnabled = verticalScrollBarEnabled
    }

    open fun requestFocus(): Boolean = false

    open fun setLayoutParams(params: ViewGroup.LayoutParams?) {
        layoutParamsRef = params
    }

    open fun getLayoutParams(): ViewGroup.LayoutParams? = layoutParamsRef

    fun interface OnClickListener {
        fun onClick(v: View)
    }

    object MeasureSpec {
        const val MODE_SHIFT = 30
        const val MODE_MASK = 0x3 shl MODE_SHIFT
        const val UNSPECIFIED = 0 shl MODE_SHIFT
        const val EXACTLY = 1 shl MODE_SHIFT
        const val AT_MOST = 2 shl MODE_SHIFT

        @JvmStatic
        fun makeMeasureSpec(size: Int, mode: Int): Int = (size and MODE_MASK.inv()) or (mode and MODE_MASK)

        @JvmStatic
        fun getMode(measureSpec: Int): Int = measureSpec and MODE_MASK

        @JvmStatic
        fun getSize(measureSpec: Int): Int = measureSpec and MODE_MASK.inv()
    }

    companion object {
        const val NO_ID = -1
    }
}

open class ViewGroup(context: Context) : View(context), ViewParent, ViewManager {
    private val children = ArrayList<View>()
    private var hierarchyChangeListener: OnHierarchyChangeListener? = null

    open fun addView(child: View) {
        val params = child.getLayoutParams() ?: LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)
        addView(child, params)
    }

    override fun addView(view: View, params: LayoutParams) {
        view.setLayoutParams(params)
        view.parentRef = this
        children.add(view)
        hierarchyChangeListener?.onChildViewAdded(this, view)
    }

    override fun updateViewLayout(view: View, params: LayoutParams) {
        view.setLayoutParams(params)
    }

    override fun removeView(view: View) {
        if (children.remove(view)) {
            if (view.parentRef === this) {
                view.parentRef = null
            }
            hierarchyChangeListener?.onChildViewRemoved(this, view)
        }
    }

    open fun getChildAt(index: Int): View? = children.getOrNull(index)

    open fun getChildCount(): Int = children.size

    open fun setOnHierarchyChangeListener(listener: OnHierarchyChangeListener?) {
        hierarchyChangeListener = listener
    }

    override fun findViewById(id: Int): View? {
        super.findViewById(id)?.let { return it }
        for (child in children) {
            child.findViewById(id)?.let { return it }
        }
        return null
    }

    open class LayoutParams(@JvmField var width: Int, @JvmField var height: Int) {
        companion object {
            const val MATCH_PARENT = -1
            const val WRAP_CONTENT = -2
        }
    }

    open class MarginLayoutParams(width: Int, height: Int) : LayoutParams(width, height) {
        @JvmField var leftMargin: Int = 0

        @JvmField var topMargin: Int = 0

        @JvmField var rightMargin: Int = 0

        @JvmField var bottomMargin: Int = 0

        private var marginStart: Int = 0
        private var marginEnd: Int = 0

        open fun setMarginStart(start: Int) {
            marginStart = start
            leftMargin = start
        }

        open fun setMarginEnd(end: Int) {
            marginEnd = end
            rightMargin = end
        }
    }

    interface OnHierarchyChangeListener {
        fun onChildViewAdded(parent: View, child: View)
        fun onChildViewRemoved(parent: View, child: View)
    }
}

interface WindowManager {
    open class LayoutParams : ViewGroup.LayoutParams(MATCH_PARENT, MATCH_PARENT) {
        @JvmField var alpha: Float = 1f

        @JvmField var flags: Int = 0

        @JvmField var softInputMode: Int = 0
    }
}

abstract class Window(private val contextRef: Context) {
    private var attributesRef = WindowManager.LayoutParams()

    open fun getContext(): Context = contextRef

    open fun addFlags(flags: Int) {
        attributesRef.flags = attributesRef.flags or flags
    }

    open fun clearFlags(flags: Int) {
        attributesRef.flags = attributesRef.flags and flags.inv()
    }

    open fun getAttributes(): WindowManager.LayoutParams = attributesRef

    open fun setAttributes(a: WindowManager.LayoutParams) {
        attributesRef = a
    }

    open fun setDimAmount(amount: Float) {}

    open fun setLayout(width: Int, height: Int) {
        attributesRef.width = width
        attributesRef.height = height
    }

    open fun setSoftInputMode(mode: Int) {
        attributesRef.softInputMode = mode
    }

    open fun setBackgroundDrawable(drawable: Drawable?) {}
}
