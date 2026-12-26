@file:Suppress("unused")

package android.util

import java.util.Base64 as JBase64

object Base64 {
    const val DEFAULT = 0
    const val NO_PADDING = 1
    const val NO_WRAP = 2
    const val CRLF = 4
    const val URL_SAFE = 8
    const val NO_CLOSE = 16

    @JvmStatic
    fun decode(str: String, flags: Int): ByteArray = decode(str.toByteArray(Charsets.US_ASCII), flags)

    @JvmStatic
    fun decode(input: ByteArray, flags: Int): ByteArray {
        val cleaned = input.filter { !it.toInt().toChar().isWhitespace() }.toByteArray()
        return if ((flags and URL_SAFE) != 0) {
            JBase64.getUrlDecoder().decode(cleaned)
        } else {
            JBase64.getDecoder().decode(cleaned)
        }
    }

    @JvmStatic
    fun encodeToString(input: ByteArray, flags: Int): String =
        String(encode(input, flags), Charsets.US_ASCII)

    @JvmStatic
    fun encode(input: ByteArray, flags: Int): ByteArray {
        var enc = if ((flags and URL_SAFE) != 0) JBase64.getUrlEncoder() else JBase64.getEncoder()
        if ((flags and NO_PADDING) != 0) enc = enc.withoutPadding()
        val encoded = enc.encode(input)
        return if ((flags and NO_WRAP) != 0 || (flags and CRLF) == 0) {
            encoded
        } else {
            encoded
        }
    }
}

object Log {
    const val VERBOSE = 2
    const val DEBUG = 3
    const val INFO = 4
    const val WARN = 5
    const val ERROR = 6
    const val ASSERT = 7

    @Volatile
    var minLevel: Int = INFO

    @JvmStatic fun v(tag: String?, msg: String?): Int = log(VERBOSE, tag, msg, null)

    @JvmStatic fun v(tag: String?, msg: String?, tr: Throwable?): Int = log(VERBOSE, tag, msg, tr)

    @JvmStatic fun d(tag: String?, msg: String?): Int = log(DEBUG, tag, msg, null)

    @JvmStatic fun d(tag: String?, msg: String?, tr: Throwable?): Int = log(DEBUG, tag, msg, tr)

    @JvmStatic fun i(tag: String?, msg: String?): Int = log(INFO, tag, msg, null)

    @JvmStatic fun i(tag: String?, msg: String?, tr: Throwable?): Int = log(INFO, tag, msg, tr)

    @JvmStatic fun w(tag: String?, msg: String?): Int = log(WARN, tag, msg, null)

    @JvmStatic fun w(tag: String?, msg: String?, tr: Throwable?): Int = log(WARN, tag, msg, tr)

    @JvmStatic fun w(tag: String?, tr: Throwable?): Int = log(WARN, tag, null, tr)

    @JvmStatic fun e(tag: String?, msg: String?): Int = log(ERROR, tag, msg, null)

    @JvmStatic fun e(tag: String?, msg: String?, tr: Throwable?): Int = log(ERROR, tag, msg, tr)

    @JvmStatic
    fun getStackTraceString(tr: Throwable?): String = tr?.stackTraceToString().orEmpty()

    @JvmStatic
    fun isLoggable(tag: String?, level: Int): Boolean = level >= minLevel

    @JvmStatic
    fun println(priority: Int, tag: String?, msg: String?): Int = log(priority, tag, msg, null)

    private fun log(level: Int, tag: String?, msg: String?, tr: Throwable?): Int {
        if (level < minLevel) return 0
        val lvl = when (level) {
            VERBOSE -> "V"
            DEBUG -> "D"
            INFO -> "I"
            WARN -> "W"
            ERROR -> "E"
            else -> "A"
        }
        System.err.println("[$lvl/${tag ?: "App"}] ${msg.orEmpty()}")
        tr?.printStackTrace(System.err)
        return 1
    }
}

class DisplayMetrics {
    @JvmField var density: Float = 1f

    @JvmField var scaledDensity: Float = 1f

    @JvmField var densityDpi: Int = 160

    @JvmField var widthPixels: Int = 1920

    @JvmField var heightPixels: Int = 1080

    @JvmField var xdpi: Float = 160f

    @JvmField var ydpi: Float = 160f
}
