@file:Suppress("unused")

package logcat

enum class LogPriority(val priorityInt: Int) {
    VERBOSE(2),
    DEBUG(3),
    INFO(4),
    WARN(5),
    ERROR(6),
    ASSERT(7),
}

fun Throwable.asLog(): String = stackTraceToString()

inline fun Any.logcat(
    priority: LogPriority = LogPriority.DEBUG,
    tag: String? = null,
    message: () -> String,
) {
    if (priority.priorityInt >= LogPriority.INFO.priorityInt) {
        System.err.println("[${priority.name}/${tag ?: this::class.java.simpleName}] ${message()}")
    }
}
