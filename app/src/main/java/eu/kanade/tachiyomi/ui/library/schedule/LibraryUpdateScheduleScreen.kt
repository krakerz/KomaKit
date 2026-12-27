package eu.kanade.tachiyomi.ui.library.schedule

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import cafe.adriel.voyager.core.model.rememberScreenModel
import cafe.adriel.voyager.navigator.LocalNavigator
import cafe.adriel.voyager.navigator.currentOrThrow
import com.google.android.material.timepicker.MaterialTimePicker
import com.google.android.material.timepicker.TimeFormat
import eu.kanade.presentation.category.components.CategoryDeleteDialog
import eu.kanade.presentation.library.schedule.LibraryUpdateScheduleScreen
import eu.kanade.presentation.library.schedule.scheduleTimeText
import eu.kanade.presentation.util.Screen
import eu.kanade.tachiyomi.ui.main.MainActivity
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.coroutines.flow.collectLatest
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.i18n.stringResource
import tachiyomi.presentation.core.screens.LoadingScreen
import java.time.LocalTime

class LibraryUpdateScheduleScreen : Screen() {
    @Composable
    override fun Content() {
        val context = LocalContext.current
        val navigator = LocalNavigator.currentOrThrow
        val screenModel = rememberScreenModel { LibraryUpdateScheduleScreenModel() }

        val state by screenModel.state.collectAsState()

        LifecycleResumeEffect(Unit) {
            screenModel.refresh()
            onPauseOrDispose {}
        }

        if (state is LibraryUpdateScheduleScreenState.Loading) {
            LoadingScreen()
            return
        }

        val successState = state as LibraryUpdateScheduleScreenState.Success

        LibraryUpdateScheduleScreen(
            state = successState,
            onClickCreate = { screenModel.showDialog(LibraryUpdateScheduleDialog.Create) },
            onClickEdit = { screenModel.showDialog(LibraryUpdateScheduleDialog.Edit(it)) },
            onClickDelete = { screenModel.showDialog(LibraryUpdateScheduleDialog.Delete(it)) },
            onDaysChange = screenModel::setDays,
            onExactChange = {
                screenModel.setExact(it)
                if (it && !successState.exactAllowed) {
                    openExactAlarmSettings(context)
                }
            },
            onClickExactPermission = { openExactAlarmSettings(context) },
            navigateUp = navigator::pop,
        )

        val dialog = successState.dialog
        LaunchedEffect(dialog) {
            when (dialog) {
                LibraryUpdateScheduleDialog.Create -> showTimePicker(
                    context = context,
                    initialTime = null,
                    onConfirm = screenModel::addTime,
                    onDismiss = screenModel::dismissDialog,
                )
                is LibraryUpdateScheduleDialog.Edit -> showTimePicker(
                    context = context,
                    initialTime = dialog.time,
                    onConfirm = { screenModel.editTime(dialog.time, it) },
                    onDismiss = screenModel::dismissDialog,
                )
                // After a process death the system restores the picker, but not the dialog state it belongs to
                null, is LibraryUpdateScheduleDialog.Delete -> findTimePicker(context)?.dismissAllowingStateLoss()
            }
        }

        if (dialog is LibraryUpdateScheduleDialog.Delete) {
            CategoryDeleteDialog(
                onDismissRequest = screenModel::dismissDialog,
                onDelete = { screenModel.deleteTime(dialog.time) },
                title = stringResource(KMR.strings.update_schedule_delete_time),
                text = stringResource(
                    KMR.strings.update_schedule_delete_time_confirmation,
                    scheduleTimeText(dialog.time),
                ),
            )
        }

        LaunchedEffect(Unit) {
            screenModel.events.collectLatest { event ->
                if (event is LibraryUpdateScheduleEvent.LocalizedMessage) {
                    context.toast(event.stringRes)
                }
            }
        }
    }
}

private const val TIME_PICKER_TAG = "library_update_schedule_time_picker"

private fun findTimePicker(context: Context): MaterialTimePicker? {
    val fragmentManager = (context as? MainActivity)?.supportFragmentManager
    return fragmentManager?.findFragmentByTag(TIME_PICKER_TAG) as? MaterialTimePicker
}

private fun showTimePicker(
    context: Context,
    initialTime: LocalTime?,
    onConfirm: (LocalTime) -> Unit,
    onDismiss: () -> Unit,
) {
    val activity = context as? MainActivity
    if (activity == null || activity.supportFragmentManager.isStateSaved) {
        onDismiss()
        return
    }

    // After a rotation the system has already restored the picker, only without its listeners
    val restoredPicker = findTimePicker(activity)?.takeUnless { it.isRemoving }
    val picker = restoredPicker ?: MaterialTimePicker.Builder()
        .setTitleText(KMR.strings.update_schedule_time.getString(activity))
        .setInputMode(MaterialTimePicker.INPUT_MODE_CLOCK)
        .setTimeFormat(if (DateFormat.is24HourFormat(activity)) TimeFormat.CLOCK_24H else TimeFormat.CLOCK_12H)
        .apply {
            if (initialTime != null) {
                setHour(initialTime.hour)
                setMinute(initialTime.minute)
            }
        }
        .build()

    picker.clearOnPositiveButtonClickListeners()
    picker.clearOnDismissListeners()
    picker.addOnPositiveButtonClickListener {
        onConfirm(LocalTime.of(picker.hour, picker.minute))
    }
    picker.addOnDismissListener {
        // Also called when a rotation tears the picker down, it comes back then
        if (!activity.isChangingConfigurations) onDismiss()
    }

    if (restoredPicker == null) {
        picker.show(activity.supportFragmentManager, TIME_PICKER_TAG)
    }
}

private fun openExactAlarmSettings(context: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    try {
        context.startActivity(
            Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, "package:${context.packageName}".toUri()),
        )
    } catch (_: ActivityNotFoundException) {
        context.toast(MR.strings.battery_optimization_setting_activity_not_found)
    }
}
