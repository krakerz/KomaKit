@file:Suppress("unused")

package android.app

import android.content.Context
import android.content.DialogInterface
import android.view.Display
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.widget.Button

private class DesktopWindow(context: Context) : Window(context)

open class Dialog @JvmOverloads constructor(
    private val contextRef: Context,
    themeResId: Int = 0,
) : DialogInterface {
    private var showing: Boolean = false
    private var contentView: View? = null
    private var onDismissListener: DialogInterface.OnDismissListener? = null
    private var onCancelListener: DialogInterface.OnCancelListener? = null
    private var onShowListener: DialogInterface.OnShowListener? = null
    private val windowRef: Window = DesktopWindow(contextRef)

    open fun getContext(): Context = contextRef

    open fun getWindow(): Window? = windowRef

    open fun isShowing(): Boolean = showing

    open fun show() {
        showing = true
        onShowListener?.onShow(this)
    }

    override fun dismiss() {
        if (!showing) return
        showing = false
        onDismissListener?.onDismiss(this)
    }

    override fun cancel() {
        onCancelListener?.onCancel(this)
        dismiss()
    }

    open fun setContentView(view: View) {
        contentView = view
    }

    open fun setContentView(view: View, params: ViewGroup.LayoutParams?) {
        view.setLayoutParams(params)
        contentView = view
    }

    open fun setOnDismissListener(listener: DialogInterface.OnDismissListener?) {
        onDismissListener = listener
    }

    open fun setOnCancelListener(listener: DialogInterface.OnCancelListener?) {
        onCancelListener = listener
    }

    open fun setOnShowListener(listener: DialogInterface.OnShowListener?) {
        onShowListener = listener
    }
}

open class AlertDialog(
    context: Context,
    themeResId: Int = 0,
) : Dialog(context, themeResId) {
    private val buttons = HashMap<Int, Button>()

    internal fun setButton(whichButton: Int, text: CharSequence?, listener: DialogInterface.OnClickListener?) {
        val button = Button(getContext()).apply {
            setText(text)
            if (listener != null) {
                setOnClickListener {
                    listener.onClick(this@AlertDialog, whichButton)
                }
            }
        }
        buttons[whichButton] = button
    }

    open fun getButton(whichButton: Int): Button? = buttons[whichButton]

    open class Builder(private val context: Context) {
        private var title: CharSequence? = null
        private var message: CharSequence? = null
        private var view: View? = null
        private var positiveText: CharSequence? = null
        private var positiveListener: DialogInterface.OnClickListener? = null
        private var negativeText: CharSequence? = null
        private var negativeListener: DialogInterface.OnClickListener? = null
        private var onDismissListener: DialogInterface.OnDismissListener? = null

        open fun setTitle(title: CharSequence?): Builder = apply { this.title = title }

        open fun setMessage(message: CharSequence?): Builder = apply { this.message = message }

        open fun setView(view: View?): Builder = apply { this.view = view }

        open fun setPositiveButton(textId: Int, listener: DialogInterface.OnClickListener?): Builder = apply {
            positiveText = null
            positiveListener = listener
        }

        open fun setPositiveButton(text: CharSequence?, listener: DialogInterface.OnClickListener?): Builder = apply {
            positiveText = text
            positiveListener = listener
        }

        open fun setNegativeButton(textId: Int, listener: DialogInterface.OnClickListener?): Builder = apply {
            negativeText = null
            negativeListener = listener
        }

        open fun setNegativeButton(text: CharSequence?, listener: DialogInterface.OnClickListener?): Builder = apply {
            negativeText = text
            negativeListener = listener
        }

        open fun setOnDismissListener(onDismissListener: DialogInterface.OnDismissListener?): Builder = apply {
            this.onDismissListener = onDismissListener
        }

        open fun create(): AlertDialog = AlertDialog(context).apply {
            view?.let { setContentView(it) }
            if (positiveText != null || positiveListener != null) {
                setButton(DialogInterface.BUTTON_POSITIVE, positiveText, positiveListener)
            }
            if (negativeText != null || negativeListener != null) {
                setButton(DialogInterface.BUTTON_NEGATIVE, negativeText, negativeListener)
            }
            setOnDismissListener(onDismissListener)
        }

        open fun show(): AlertDialog = create().also { it.show() }
    }
}

open class Presentation(context: Context, display: Display) : Dialog(context)
