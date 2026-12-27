package tachiyomi.domain.library.service

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.parallel.Execution
import org.junit.jupiter.api.parallel.ExecutionMode
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime

@Execution(ExecutionMode.CONCURRENT)
class LibraryUpdateScheduleTest {

    private val berlin = ZoneId.of("Europe/Berlin")
    private val everyDay = DayOfWeek.entries.toSet()

    private fun at(dateTime: String, zone: ZoneId = berlin) = LocalDateTime.parse(dateTime).atZone(zone)

    private fun times(vararg times: String) = times.map(LocalTime::parse).toSet()

    private fun next(times: Set<LocalTime>, now: ZonedDateTime, days: Set<DayOfWeek> = everyDay) =
        LibraryUpdateSchedule.nextRun(times, days, now)

    // 2026-06-10 is a Wednesday

    @Test
    fun `One time runs today when still ahead, otherwise tomorrow`() {
        next(times("06:00"), at("2026-06-10T05:59:59")) shouldBe at("2026-06-10T06:00")
        next(times("06:00"), at("2026-06-10T06:00:01")) shouldBe at("2026-06-11T06:00")
    }

    @Test
    fun `Several times pick the nearest regardless of order`() {
        val times = times("18:00", "06:00", "12:30")

        next(times, at("2026-06-10T05:00")) shouldBe at("2026-06-10T06:00")
        next(times, at("2026-06-10T07:00")) shouldBe at("2026-06-10T12:30")
        next(times, at("2026-06-10T13:00")) shouldBe at("2026-06-10T18:00")
        next(times, at("2026-06-10T19:00")) shouldBe at("2026-06-11T06:00")
    }

    @Test
    fun `Midnight belongs to the day it starts`() {
        next(times("00:00"), at("2026-06-10T23:59")) shouldBe at("2026-06-11T00:00")
        next(times("00:00"), at("2026-06-10T12:00"), setOf(DayOfWeek.FRIDAY)) shouldBe at("2026-06-12T00:00")
    }

    @Test
    fun `Now equal to a time moves on to the following run`() {
        next(times("06:00"), at("2026-06-10T06:00")) shouldBe at("2026-06-11T06:00")
        next(times("06:00", "18:00"), at("2026-06-10T06:00")) shouldBe at("2026-06-10T18:00")
    }

    @Test
    fun `Only selected weekdays are used`() {
        val days = setOf(DayOfWeek.MONDAY, DayOfWeek.FRIDAY)

        next(times("06:00"), at("2026-06-10T05:00"), days) shouldBe at("2026-06-12T06:00")
        next(times("06:00"), at("2026-06-12T07:00"), days) shouldBe at("2026-06-15T06:00")
    }

    @Test
    fun `Single weekday already passed today runs next week`() {
        val days = setOf(DayOfWeek.WEDNESDAY)

        next(times("06:00"), at("2026-06-10T05:00"), days) shouldBe at("2026-06-10T06:00")
        next(times("06:00"), at("2026-06-10T07:00"), days) shouldBe at("2026-06-17T06:00")
        next(times("06:00"), at("2026-06-10T06:00"), days) shouldBe at("2026-06-17T06:00")
    }

    @Test
    fun `No times or no days means no run`() {
        next(emptySet(), at("2026-06-10T05:00")) shouldBe null
        next(times("06:00"), at("2026-06-10T05:00"), emptySet()) shouldBe null
    }

    @Test
    fun `Time inside the DST gap shifts forward`() {
        // 02:00 -> 03:00 on 2026-03-29
        val run = next(times("02:30"), at("2026-03-29T01:00"))

        run shouldBe at("2026-03-29T03:30")
        run!!.toInstant() shouldBe Instant.parse("2026-03-29T01:30:00Z")
        next(times("02:30"), run) shouldBe at("2026-03-30T02:30")
    }

    @Test
    fun `Time inside the DST overlap runs once at the earlier offset`() {
        // 03:00 -> 02:00 on 2026-10-25
        val run = next(times("02:30"), at("2026-10-25T01:00"))!!

        run.toInstant() shouldBe Instant.parse("2026-10-25T00:30:00Z")
        next(times("02:30"), run) shouldBe at("2026-10-26T02:30")

        // Between both offsets, and at the second 02:30
        next(times("02:30"), run.plusMinutes(45)) shouldBe at("2026-10-26T02:30")
        next(times("02:30"), run.withLaterOffsetAtOverlap()) shouldBe at("2026-10-26T02:30")
    }

    @Test
    fun `The zone of now decides the local time and weekday`() {
        val tokyo = ZoneId.of("Asia/Tokyo")
        // Wednesday 23:00 in Berlin is already Thursday 06:00 in Tokyo
        val now = at("2026-06-10T23:00")
        val days = setOf(DayOfWeek.THURSDAY)

        next(times("07:00"), now, days) shouldBe at("2026-06-11T07:00")
        next(times("07:00"), now.withZoneSameInstant(tokyo), days) shouldBe at("2026-06-11T07:00", tokyo)
    }

    @Test
    fun `Malformed times are ignored`() {
        LibraryUpdateSchedule.parseTimes(
            setOf("06:00", "23:59", "00:00", "", "6:00", "24:00", "12:60", "12", "12:00:30", " 07:00", "abc"),
        ) shouldBe times("06:00", "23:59", "00:00")
    }

    @Test
    fun `Malformed days are ignored`() {
        LibraryUpdateSchedule.parseDays(setOf("1", "7", "0", "8", "-1", "", "MONDAY", "1.5")) shouldBe
            setOf(DayOfWeek.MONDAY, DayOfWeek.SUNDAY)
    }

    @Test
    fun `Formatted values parse back`() {
        val times = times("00:00", "06:05", "18:30")

        LibraryUpdateSchedule.formatTimes(times) shouldBe setOf("00:00", "06:05", "18:30")
        LibraryUpdateSchedule.parseTimes(LibraryUpdateSchedule.formatTimes(times)) shouldBe times
        LibraryUpdateSchedule.formatDays(everyDay) shouldBe setOf("1", "2", "3", "4", "5", "6", "7")
        LibraryUpdateSchedule.parseDays(LibraryUpdateSchedule.formatDays(everyDay)) shouldBe everyDay
    }
}
