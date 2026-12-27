package eu.kanade.presentation.library.schedule

import android.icu.util.TimeZone
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.tooling.preview.PreviewLightDark
import androidx.compose.ui.unit.dp
import eu.kanade.presentation.category.components.CategoryFloatingActionButton
import eu.kanade.presentation.components.AppBar
import eu.kanade.presentation.more.settings.widget.PreferenceGroupHeader
import eu.kanade.presentation.more.settings.widget.SwitchPreferenceWidget
import eu.kanade.presentation.more.settings.widget.TextPreferenceWidget
import eu.kanade.presentation.theme.TachiyomiPreviewTheme
import eu.kanade.tachiyomi.ui.library.schedule.LibraryUpdateScheduleScreenState
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.persistentSetOf
import kotlinx.collections.immutable.toImmutableSet
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.components.LabeledCheckbox
import tachiyomi.presentation.core.components.material.Scaffold
import tachiyomi.presentation.core.components.material.padding
import tachiyomi.presentation.core.i18n.stringResource
import java.time.DayOfWeek
import java.time.LocalTime
import java.time.ZonedDateTime
import java.time.format.TextStyle
import java.time.temporal.WeekFields
import java.util.Date
import java.util.Locale
import android.icu.text.DateFormat as IcuDateFormat
import android.text.format.DateFormat as AndroidDateFormat

@Composable
fun LibraryUpdateScheduleScreen(
    state: LibraryUpdateScheduleScreenState.Success,
    onClickCreate: () -> Unit,
    onClickEdit: (LocalTime) -> Unit,
    onClickDelete: (LocalTime) -> Unit,
    onDaysChange: (Set<DayOfWeek>) -> Unit,
    onExactChange: (Boolean) -> Unit,
    onClickExactPermission: () -> Unit,
    navigateUp: () -> Unit,
) {
    val lazyListState = rememberLazyListState()
    Scaffold(
        topBar = { scrollBehavior ->
            AppBar(
                navigateUp = navigateUp,
                title = stringResource(KMR.strings.update_schedule),
                scrollBehavior = scrollBehavior,
            )
        },
        floatingActionButton = {
            CategoryFloatingActionButton(
                lazyListState = lazyListState,
                onCreate = onClickCreate,
            )
        },
    ) { paddingValues ->
        // The Scaffold's padding already keeps the last item above the Add button
        LazyColumn(
            state = lazyListState,
            contentPadding = paddingValues,
        ) {
            item(key = "next-run") {
                TextPreferenceWidget(
                    title = state.nextRun
                        ?.let { stringResource(KMR.strings.update_schedule_next, nextRunText(it)) }
                        ?: stringResource(KMR.strings.update_schedule_none_planned),
                )
            }

            item(key = "times-header") {
                PreferenceGroupHeader(title = stringResource(KMR.strings.update_schedule_times))
            }
            if (state.isEmpty) {
                item(key = "times-empty") {
                    TextPreferenceWidget(subtitle = stringResource(KMR.strings.update_schedule_empty))
                }
            }
            items(state.times, key = { "time-$it" }) { time ->
                ScheduleTimeListItem(
                    time = time,
                    onClick = { onClickEdit(time) },
                    onDelete = { onClickDelete(time) },
                    modifier = Modifier
                        .animateItem()
                        .padding(
                            horizontal = MaterialTheme.padding.medium,
                            vertical = MaterialTheme.padding.extraSmall,
                        ),
                )
            }

            item(key = "behavior-header") {
                Spacer(modifier = Modifier.height(12.dp))
                PreferenceGroupHeader(title = stringResource(MR.strings.pref_behavior))
            }
            item(key = "days") {
                ScheduleDaysPreference(
                    days = state.days,
                    onDaysChange = onDaysChange,
                )
            }
            item(key = "exact") {
                SwitchPreferenceWidget(
                    title = stringResource(KMR.strings.update_schedule_exact),
                    subtitle = stringResource(
                        if (state.exact) {
                            KMR.strings.update_schedule_exact_on_summary
                        } else {
                            KMR.strings.update_schedule_exact_off_summary
                        },
                    ),
                    checked = state.exact,
                    onCheckedChanged = onExactChange,
                )
            }
            if (state.exact && !state.exactAllowed) {
                item(key = "exact-permission") {
                    TextPreferenceWidget(
                        title = stringResource(KMR.strings.update_schedule_exact_permission),
                        subtitle = stringResource(KMR.strings.update_schedule_exact_no_permission),
                        onPreferenceClick = onClickExactPermission,
                    )
                }
            }
        }
    }
}

@Composable
private fun ScheduleTimeListItem(
    time: LocalTime,
    onClick: () -> Unit,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
) {
    ElevatedCard(modifier = modifier) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(
                    horizontal = MaterialTheme.padding.medium,
                    vertical = MaterialTheme.padding.small,
                ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(imageVector = Icons.Outlined.Schedule, contentDescription = null)
            Text(
                text = scheduleTimeText(time),
                modifier = Modifier
                    .weight(1f)
                    .padding(start = MaterialTheme.padding.medium),
            )
            IconButton(onClick = onDelete) {
                Icon(
                    imageVector = Icons.Outlined.Delete,
                    contentDescription = stringResource(MR.strings.action_delete),
                )
            }
        }
    }
}

/** Same look as MultiSelectListPreferenceWidget, which only takes string values backed by a preference. */
@Composable
private fun ScheduleDaysPreference(
    days: Set<DayOfWeek>,
    onDaysChange: (Set<DayOfWeek>) -> Unit,
) {
    var isDialogShown by remember { mutableStateOf(false) }

    TextPreferenceWidget(
        title = stringResource(KMR.strings.update_schedule_days),
        subtitle = scheduleDaysText(days),
        onPreferenceClick = { isDialogShown = true },
    )

    if (isDialogShown) {
        val locale = LocalConfiguration.current.locales[0]
        val selected = remember { days.toMutableStateList() }
        AlertDialog(
            onDismissRequest = { isDialogShown = false },
            title = { Text(text = stringResource(KMR.strings.update_schedule_days)) },
            text = {
                LazyColumn {
                    items(weekDays(locale)) { day ->
                        LabeledCheckbox(
                            label = day.getDisplayName(TextStyle.FULL, locale),
                            checked = day in selected,
                            onCheckedChange = {
                                if (it) {
                                    selected.add(day)
                                } else {
                                    selected.remove(day)
                                }
                            },
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        onDaysChange(selected.toSet())
                        isDialogShown = false
                    },
                ) {
                    Text(text = stringResource(MR.strings.action_ok))
                }
            },
            dismissButton = {
                TextButton(onClick = { isDialogShown = false }) {
                    Text(text = stringResource(MR.strings.action_cancel))
                }
            },
        )
    }
}

/** Times and days in one line, e.g. "06:00, 18:00 · Every day". */
@Composable
fun scheduleSummaryText(times: List<LocalTime>, days: Set<DayOfWeek>): String {
    if (times.isEmpty()) return stringResource(KMR.strings.update_schedule_empty)
    val timesText = times.map { scheduleTimeText(it) }.joinToString()
    return "$timesText · ${scheduleDaysText(days)}"
}

/** The time in the device's language and 12/24-hour setting. */
@Composable
fun scheduleTimeText(time: LocalTime): String {
    // A plain time of day: formatted in UTC, so that no clock change can shift it
    return formatDate(
        date = Date(time.toSecondOfDay() * 1000L),
        zoneId = "UTC",
        dateSkeleton = "",
    )
}

@Composable
private fun scheduleDaysText(days: Set<DayOfWeek>): String {
    val locale = LocalConfiguration.current.locales[0]
    return when (days.size) {
        0 -> stringResource(KMR.strings.update_schedule_no_days)
        DayOfWeek.entries.size -> stringResource(KMR.strings.update_schedule_every_day)
        else -> weekDays(locale)
            .filter { it in days }
            .joinToString { it.getDisplayName(TextStyle.SHORT, locale) }
    }
}

@Composable
private fun nextRunText(nextRun: ZonedDateTime): String {
    return formatDate(
        date = Date.from(nextRun.toInstant()),
        zoneId = nextRun.zone.id,
        dateSkeleton = "EEEEdMMMM",
    )
}

@Composable
private fun formatDate(date: Date, zoneId: String, dateSkeleton: String): String {
    val locale = LocalConfiguration.current.locales[0]
    val timeSkeleton = if (AndroidDateFormat.is24HourFormat(LocalContext.current)) "Hm" else "hm"
    return remember(date, zoneId, dateSkeleton, timeSkeleton, locale) {
        // ICU instead of java.time: some languages use pattern letters that older java.time versions reject
        IcuDateFormat.getInstanceForSkeleton(dateSkeleton + timeSkeleton, locale)
            .apply { timeZone = TimeZone.getTimeZone(zoneId) }
            .format(date)
    }
}

/** All days, starting with the locale's first day of the week. */
private fun weekDays(locale: Locale): List<DayOfWeek> {
    val firstDay = WeekFields.of(locale).firstDayOfWeek
    return List(DayOfWeek.entries.size) { firstDay.plus(it.toLong()) }
}

@PreviewLightDark
@Composable
private fun LibraryUpdateScheduleScreenPreview() {
    TachiyomiPreviewTheme {
        LibraryUpdateScheduleScreen(
            state = LibraryUpdateScheduleScreenState.Success(
                times = persistentListOf(LocalTime.of(6, 0), LocalTime.of(18, 0)),
                days = DayOfWeek.entries.toImmutableSet(),
                exact = true,
                exactAllowed = false,
                nextRun = ZonedDateTime.now(),
            ),
            onClickCreate = {},
            onClickEdit = {},
            onClickDelete = {},
            onDaysChange = {},
            onExactChange = {},
            onClickExactPermission = {},
            navigateUp = {},
        )
    }
}

@PreviewLightDark
@Composable
private fun LibraryUpdateScheduleScreenEmptyPreview() {
    TachiyomiPreviewTheme {
        LibraryUpdateScheduleScreen(
            state = LibraryUpdateScheduleScreenState.Success(
                times = persistentListOf(),
                days = persistentSetOf(DayOfWeek.MONDAY, DayOfWeek.FRIDAY),
                exact = false,
                exactAllowed = true,
                nextRun = null,
            ),
            onClickCreate = {},
            onClickEdit = {},
            onClickDelete = {},
            onDaysChange = {},
            onExactChange = {},
            onClickExactPermission = {},
            navigateUp = {},
        )
    }
}
