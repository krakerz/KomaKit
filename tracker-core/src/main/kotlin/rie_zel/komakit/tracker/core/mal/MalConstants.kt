package rie_zel.komakit.tracker.core.mal

object MalConstants {
    const val READING = 1L
    const val COMPLETED = 2L
    const val ON_HOLD = 3L
    const val DROPPED = 4L
    const val PLAN_TO_READ = 6L
    const val REREADING = 7L

    fun toApiStatus(status: Long): String? = when (status) {
        READING -> "reading"
        COMPLETED -> "completed"
        ON_HOLD -> "on_hold"
        DROPPED -> "dropped"
        PLAN_TO_READ -> "plan_to_read"
        REREADING -> "reading"
        else -> null
    }

    fun fromApiStatus(status: String?): Long = when (status) {
        "reading" -> READING
        "completed" -> COMPLETED
        "on_hold" -> ON_HOLD
        "dropped" -> DROPPED
        "plan_to_read" -> PLAN_TO_READ
        else -> READING
    }
}
