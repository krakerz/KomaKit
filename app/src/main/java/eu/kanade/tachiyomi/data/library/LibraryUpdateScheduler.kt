package eu.kanade.tachiyomi.data.library

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.content.getSystemService
import logcat.LogPriority
import tachiyomi.core.common.util.system.logcat
import tachiyomi.domain.library.service.LibraryPreferences
import tachiyomi.domain.library.service.LibraryPreferences.Companion.AUTO_UPDATE_CUSTOM
import tachiyomi.domain.library.service.LibraryUpdateSchedule
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.time.ZonedDateTime

/**
 * Keeps the alarm of the custom library update schedule in line with the preferences.
 */
object LibraryUpdateScheduler {

    /**
     * Starts the update run if one is due, then arms the alarm for the next one. Safe to call at any time.
     *
     * @param interval the effective update interval, for callers that run before the preference is stored.
     * @param dropOverdue skip a due run instead of starting it, so that editing the schedule never
     * triggers an update.
     */
    @Synchronized
    fun sync(context: Context, interval: Int? = null, dropOverdue: Boolean = false) {
        val preferences = Injekt.get<LibraryPreferences>()
        val alarmManager = context.getSystemService<AlarmManager>()!!
        val alarmIntent = alarmIntent(context)

        if ((interval ?: preferences.autoUpdateInterval.get()) != AUTO_UPDATE_CUSTOM) {
            alarmManager.cancel(alarmIntent)
            preferences.autoUpdateNextRun.set(0L)
            return
        }

        val now = ZonedDateTime.now()
        if (!dropOverdue && preferences.autoUpdateNextRun.get() in 1L..now.toInstant().toEpochMilli()) {
            try {
                // Wait until it's persisted, the process may be killed once the receiver is done
                LibraryUpdateJob.enqueueScheduled(context).result.get()
            } catch (e: Exception) {
                // Still arm the next alarm, otherwise the schedule would end here
                logcat(LogPriority.ERROR, e) { "Failed to enqueue scheduled library update" }
            }
        }

        val nextRun = LibraryUpdateSchedule.nextRun(
            times = LibraryUpdateSchedule.parseTimes(preferences.autoUpdateTimes.get()),
            days = LibraryUpdateSchedule.parseDays(preferences.autoUpdateDays.get()),
            now = now,
        )
            ?.toInstant()
            ?.toEpochMilli()
        preferences.autoUpdateNextRun.set(nextRun ?: 0L)

        if (nextRun == null) {
            alarmManager.cancel(alarmIntent)
            return
        }

        if (preferences.autoUpdateExact.get() && canUseExactAlarms(context)) {
            try {
                alarmManager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, nextRun, alarmIntent)
                return
            } catch (e: SecurityException) {
                // The permission can be revoked between the check and the call
                logcat(LogPriority.WARN, e) { "Exact alarm not allowed, using an inexact one" }
            }
        }
        alarmManager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, nextRun, alarmIntent)
    }

    fun canUseExactAlarms(context: Context): Boolean {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
            context.getSystemService<AlarmManager>()!!.canScheduleExactAlarms()
    }

    private fun alarmIntent(context: Context): PendingIntent {
        return PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, LibraryUpdateAlarmReceiver::class.java)
                .setAction(LibraryUpdateAlarmReceiver.ACTION_ALARM),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
