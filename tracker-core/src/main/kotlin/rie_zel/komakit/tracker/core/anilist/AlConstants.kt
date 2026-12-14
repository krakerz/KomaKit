package rie_zel.komakit.tracker.core.anilist

object AlConstants {
    const val READING = 1L
    const val COMPLETED = 2L
    const val ON_HOLD = 3L
    const val DROPPED = 4L
    const val PLAN_TO_READ = 5L
    const val REREADING = 6L

    const val POINT_100 = "POINT_100"
    const val POINT_10 = "POINT_10"
    const val POINT_10_DECIMAL = "POINT_10_DECIMAL"
    const val POINT_5 = "POINT_5"
    const val POINT_3 = "POINT_3"

    fun toApiStatus(status: Long): String = when (status) {
        READING -> "CURRENT"
        COMPLETED -> "COMPLETED"
        ON_HOLD -> "PAUSED"
        DROPPED -> "DROPPED"
        PLAN_TO_READ -> "PLANNING"
        REREADING -> "REPEATING"
        else -> throw NotImplementedError("Unknown status: $status")
    }

    fun fromApiStatus(status: String): Long = when (status) {
        "CURRENT" -> READING
        "COMPLETED" -> COMPLETED
        "PAUSED" -> ON_HOLD
        "DROPPED" -> DROPPED
        "PLANNING" -> PLAN_TO_READ
        "REPEATING" -> REREADING
        else -> throw NotImplementedError("Unknown status: $status")
    }

    fun toApiScore(score: Double, scoreType: String): String = when (scoreType) {
        POINT_10 -> (score.toInt() / 10).toString()
        POINT_100 -> score.toInt().toString()
        POINT_5 -> when {
            score == 0.0 -> "0"
            score < 30 -> "1"
            score < 50 -> "2"
            score < 70 -> "3"
            score < 90 -> "4"
            else -> "5"
        }
        POINT_3 -> when {
            score == 0.0 -> "0"
            score <= 35 -> ":("
            score <= 60 -> ":|"
            else -> ":)"
        }
        POINT_10_DECIMAL -> (score / 10).toString()
        else -> throw NotImplementedError("Unknown score type")
    }
}
