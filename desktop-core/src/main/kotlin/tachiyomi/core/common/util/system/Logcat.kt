@file:Suppress("unused")

package tachiyomi.core.common.util.system

import logcat.LogPriority

inline fun Any.logcat(
    priority: LogPriority = LogPriority.DEBUG,
    throwable: Throwable? = null,
    tag: String? = null,
    message: () -> String,
) {
    if (priority.priorityInt >= LogPriority.INFO.priorityInt) {
        System.err.println("[${priority.name}/${tag ?: this::class.java.simpleName}] ${message()}")
        throwable?.printStackTrace(System.err)
    }
}
