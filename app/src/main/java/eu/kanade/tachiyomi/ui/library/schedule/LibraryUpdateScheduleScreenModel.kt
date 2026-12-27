package eu.kanade.tachiyomi.ui.library.schedule

import android.app.Application
import androidx.compose.runtime.Immutable
import cafe.adriel.voyager.core.model.StateScreenModel
import cafe.adriel.voyager.core.model.screenModelScope
import dev.icerock.moko.resources.StringResource
import eu.kanade.tachiyomi.data.library.LibraryUpdateScheduler
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.ImmutableSet
import kotlinx.collections.immutable.toImmutableList
import kotlinx.collections.immutable.toImmutableSet
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.domain.library.service.LibraryPreferences
import tachiyomi.domain.library.service.LibraryUpdateSchedule
import tachiyomi.i18n.kmk.KMR
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime

class LibraryUpdateScheduleScreenModel(
    private val context: Application = Injekt.get(),
    private val preferences: LibraryPreferences = Injekt.get(),
) : StateScreenModel<LibraryUpdateScheduleScreenState>(LibraryUpdateScheduleScreenState.Loading) {

    private val _events: Channel<LibraryUpdateScheduleEvent> = Channel(Int.MAX_VALUE)
    val events = _events.receiveAsFlow()

    private val exactAllowed = MutableStateFlow(LibraryUpdateScheduler.canUseExactAlarms(context))

    init {
        screenModelScope.launchIO {
            combine(
                preferences.autoUpdateTimes.changes(),
                preferences.autoUpdateDays.changes(),
                preferences.autoUpdateExact.changes(),
                preferences.autoUpdateNextRun.changes(),
                exactAllowed,
            ) { times, days, exact, nextRun, exactAllowed ->
                LibraryUpdateScheduleScreenState.Success(
                    times = LibraryUpdateSchedule.parseTimes(times).sorted().toImmutableList(),
                    days = LibraryUpdateSchedule.parseDays(days).sorted().toImmutableSet(),
                    exact = exact,
                    exactAllowed = exactAllowed,
                    nextRun = nextRun.takeIf { it > 0L }
                        ?.let { Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()) },
                )
            }
                .collectLatest { new ->
                    mutableState.update {
                        new.copy(dialog = (it as? LibraryUpdateScheduleScreenState.Success)?.dialog)
                    }
                }
        }
    }

    // The preferences are written on the caller's thread, so that quick edits in a row keep their order

    fun addTime(time: LocalTime) {
        val times = storedTimes()
        if (time in times) {
            _events.trySend(LibraryUpdateScheduleEvent.DuplicateTime)
            return
        }
        saveTimes(times + time)
    }

    fun editTime(old: LocalTime, new: LocalTime) {
        if (old == new) return
        val times = storedTimes()
        if (new in times) {
            _events.trySend(LibraryUpdateScheduleEvent.DuplicateTime)
            return
        }
        saveTimes(times - old + new)
    }

    fun deleteTime(time: LocalTime) {
        saveTimes(storedTimes() - time)
    }

    fun setDays(days: Set<DayOfWeek>) {
        preferences.autoUpdateDays.set(LibraryUpdateSchedule.formatDays(days))
        sync(dropOverdue = true)
    }

    fun setExact(exact: Boolean) {
        preferences.autoUpdateExact.set(exact)
        sync(dropOverdue = false)
    }

    /**
     * Call when the page resumes, the exact alarm permission may have changed in the system settings.
     */
    fun refresh() {
        exactAllowed.value = LibraryUpdateScheduler.canUseExactAlarms(context)
        sync(dropOverdue = false)
    }

    fun showDialog(dialog: LibraryUpdateScheduleDialog) {
        mutableState.update {
            when (it) {
                LibraryUpdateScheduleScreenState.Loading -> it
                is LibraryUpdateScheduleScreenState.Success -> it.copy(dialog = dialog)
            }
        }
    }

    fun dismissDialog() {
        mutableState.update {
            when (it) {
                LibraryUpdateScheduleScreenState.Loading -> it
                is LibraryUpdateScheduleScreenState.Success -> it.copy(dialog = null)
            }
        }
    }

    private fun storedTimes(): Set<LocalTime> = LibraryUpdateSchedule.parseTimes(preferences.autoUpdateTimes.get())

    private fun saveTimes(times: Set<LocalTime>) {
        preferences.autoUpdateTimes.set(LibraryUpdateSchedule.formatTimes(times))
        sync(dropOverdue = true)
    }

    private fun sync(dropOverdue: Boolean) {
        // Not in screenModelScope: leaving the page right after an edit must not skip arming the alarm
        launchIO {
            LibraryUpdateScheduler.sync(context, dropOverdue = dropOverdue)
        }
    }
}

sealed class LibraryUpdateScheduleEvent {
    sealed class LocalizedMessage(val stringRes: StringResource) : LibraryUpdateScheduleEvent()
    data object DuplicateTime : LocalizedMessage(KMR.strings.update_schedule_time_exists)
}

sealed class LibraryUpdateScheduleDialog {
    data object Create : LibraryUpdateScheduleDialog()
    data class Edit(val time: LocalTime) : LibraryUpdateScheduleDialog()
    data class Delete(val time: LocalTime) : LibraryUpdateScheduleDialog()
}

sealed class LibraryUpdateScheduleScreenState {

    @Immutable
    data object Loading : LibraryUpdateScheduleScreenState()

    @Immutable
    data class Success(
        /** Sorted, earliest first. */
        val times: ImmutableList<LocalTime>,
        /** Iterates Monday to Sunday. */
        val days: ImmutableSet<DayOfWeek>,
        val exact: Boolean,
        /** Whether the system lets the app use exact alarms. */
        val exactAllowed: Boolean,
        /** In the device's time zone, null when no update is planned. */
        val nextRun: ZonedDateTime?,
        val dialog: LibraryUpdateScheduleDialog? = null,
    ) : LibraryUpdateScheduleScreenState() {

        val isEmpty: Boolean
            get() = times.isEmpty()
    }
}
