package app.cash.quickjs

/** Thrown when a script fails. [message] is the JavaScript error's message; its frames lead the stack trace. */
class QuickJsException @JvmOverloads constructor(
    detailMessage: String,
    jsStackTrace: String? = null,
) : RuntimeException(detailMessage) {
    init {
        if (jsStackTrace != null) addJavaScriptStack(this, jsStackTrace)
    }

    internal companion object {
        private val FRAME = Regex("""\s*at (\S+) \((.+?)(?::(\d+))?(?::\d+)?\)\s*""")

        /** Puts the JavaScript frames of [jsStackTrace] on top of the stack trace of [throwable]. */
        fun addJavaScriptStack(throwable: Throwable, jsStackTrace: String) {
            val frames = jsStackTrace.lineSequence().mapNotNull(FRAME::matchEntire).map {
                val (function, file, line) = it.destructured
                StackTraceElement("JavaScript", function, file, line.toIntOrNull() ?: -1)
            }
            throwable.stackTrace = (frames + throwable.stackTrace).toList().toTypedArray()
        }
    }
}
