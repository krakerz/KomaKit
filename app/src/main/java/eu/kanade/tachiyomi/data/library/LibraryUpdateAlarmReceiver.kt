package eu.kanade.tachiyomi.data.library

import android.app.AlarmManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import logcat.LogPriority
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.core.common.util.system.logcat

/**
 * Syncs the custom library update schedule when its alarm fires, and after system events that
 * drop alarms or change when they are due.
 */
class LibraryUpdateAlarmReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action !in ACTIONS) return

        val pendingResult = goAsync()
        launchIO {
            try {
                LibraryUpdateScheduler.sync(context)
            } catch (e: Exception) {
                logcat(LogPriority.ERROR, e) { "Failed to sync the library update schedule" }
            } finally {
                pendingResult.finish()
            }
        }
    }

    companion object {
        const val ACTION_ALARM = "eu.kanade.tachiyomi.LIBRARY_UPDATE_ALARM"

        private val ACTIONS = setOf(
            ACTION_ALARM,
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED,
            Intent.ACTION_TIMEZONE_CHANGED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED,
        )
    }
}
