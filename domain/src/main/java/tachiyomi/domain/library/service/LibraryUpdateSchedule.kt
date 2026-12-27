package tachiyomi.domain.library.service

import java.time.DayOfWeek
import java.time.LocalTime
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import java.time.format.ResolverStyle
import java.util.Locale

/**
 * Next-run calculation and preference format of the custom library update schedule.
 */
object LibraryUpdateSchedule {

    private val timeFormatter = DateTimeFormatter.ofPattern("HH:mm", Locale.ROOT)
        .withResolverStyle(ResolverStyle.STRICT)

    /**
     * Returns the first scheduled moment strictly after [now], in the zone of [now],
     * or null when [times] or [days] is empty.
     */
    fun nextRun(times: Set<LocalTime>, days: Set<DayOfWeek>, now: ZonedDateTime): ZonedDateTime? {
        val today = now.toLocalDate()
        // Up to and including the same weekday next week, for a single day whose time already passed today
        return (0L..7L)
            .map(today::plusDays)
            .filter { it.dayOfWeek in days }
            .flatMap { date -> times.map { time -> ZonedDateTime.of(date, time, now.zone) } }
            .filter { it.isAfter(now) }
            .minByOrNull { it.toInstant() }
    }

    /** Malformed entries are ignored, a restored backup may hold anything. */
    fun parseTimes(values: Set<String>): Set<LocalTime> {
        return values.mapNotNullTo(mutableSetOf()) {
            try {
                LocalTime.parse(it, timeFormatter)
            } catch (_: DateTimeParseException) {
                null
            }
        }
    }

    /** Malformed entries are ignored, a restored backup may hold anything. */
    fun parseDays(values: Set<String>): Set<DayOfWeek> {
        return values.mapNotNullTo(mutableSetOf()) { value ->
            value.toIntOrNull()?.takeIf { it in 1..7 }?.let(DayOfWeek::of)
        }
    }

    fun formatTimes(times: Set<LocalTime>): Set<String> = times.mapTo(mutableSetOf(), timeFormatter::format)

    fun formatDays(days: Set<DayOfWeek>): Set<String> = days.mapTo(mutableSetOf()) { it.value.toString() }
}
