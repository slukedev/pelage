@file:OptIn(ExperimentalMaterial3Api::class)

package dev.sluke.nativegpui.controls

import android.text.format.DateFormat
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DisplayMode
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/** Rust's date picker ordinals. */
internal object DateKind {
    const val COMPACT = 0
    const val GRAPHICAL = 1

    const val DATE = 0
    const val YEAR_MONTH = 1
    const val TIME = 2
    const val DATE_TIME = 3

    fun hasDate(elements: Int) = elements != TIME
    fun hasTime(elements: Int) = elements == TIME || elements == DATE_TIME
}

/** Seconds since the epoch in the device's zone, kept pure for tests. */
internal object Dates {
    /** Years 1 to 9999 with a day to spare for any zone, so every date formats and round trips. */
    private val MIN_MILLIS = LocalDate.of(1, 1, 2).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    private val MAX_MILLIS = LocalDate.of(9999, 12, 30).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()

    fun local(seconds: Double, zone: ZoneId): java.time.LocalDateTime =
        Instant.ofEpochMilli((seconds * 1000).toLong().coerceIn(MIN_MILLIS, MAX_MILLIS)).atZone(zone).toLocalDateTime()

    /**
     * The years Material's picker offers: its default 1900 to 2100, widened to hold [year]. Its
     * state drops a selection outside them, so a date in 1899 would show as none picked.
     */
    fun pickerYears(year: Int): IntRange =
        minOf(year, DatePickerDefaults.YearRange.first)..maxOf(year, DatePickerDefaults.YearRange.last)

    fun seconds(date: LocalDate, time: LocalTime, zone: ZoneId): Double =
        date.atTime(time).atZone(zone).toInstant().toEpochMilli() / 1000.0

    /** Material's date picker speaks UTC midnights. */
    fun pickerMillis(date: LocalDate): Long = date.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()

    fun fromPickerMillis(millis: Long): LocalDate = Instant.ofEpochMilli(millis).atZone(ZoneOffset.UTC).toLocalDate()

    fun dateText(date: LocalDate, elements: Int, locale: Locale): String =
        if (elements == DateKind.YEAR_MONTH) {
            date.format(DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(locale, "MMMMyyyy"), locale))
        } else {
            date.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))
        }

    fun timeText(time: LocalTime, is24: Boolean, locale: Locale): String =
        time.format(DateTimeFormatter.ofPattern(if (is24) "HH:mm" else "h:mm a", locale))
}

/**
 * `native_date_picker`: field-like outlined buttons with the date and time, each opening
 * Material's date picker or time picker dialog; graphical shows the calendar inline. Seconds are
 * kept as they were: Material's pickers have none.
 */
@Composable
internal fun DatePickerControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val zone = remember { ZoneId.systemDefault() }
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0]
    val is24 = DateFormat.is24HourFormat(context)
    val seconds = node.double(Prop.VALUE, 0.0)
    val shown = Dates.local(seconds, zone)
    val elements = node.int(Prop.DATE_ELEMENTS, DateKind.DATE_TIME)
    val enabled = node.enabled()
    val view = LocalView.current
    val set = { date: LocalDate, time: LocalTime ->
        val next = Dates.seconds(date, time.withSecond(shown.second), zone)
        node.props[Prop.VALUE] = next
        Haptics.confirm(view)
        host.sendNumber(node, next)
    }
    if (node.int(Prop.STYLE, DateKind.COMPACT) == DateKind.GRAPHICAL) {
        val state = rememberDatePickerState(
            initialSelectedDateMillis = Dates.pickerMillis(shown.toLocalDate()),
            yearRange = Dates.pickerYears(shown.year),
        )
        LaunchedEffect(state.selectedDateMillis) {
            val millis = state.selectedDateMillis ?: return@LaunchedEffect
            val date = Dates.fromPickerMillis(millis)
            if (date != Dates.local(node.double(Prop.VALUE, 0.0), zone).toLocalDate()) set(date, shown.toLocalTime())
        }
        Box(modifier.described(node.label())) {
            DatePicker(state, title = null, headline = null, showModeToggle = false)
        }
        return
    }
    var dialog by remember { mutableIntStateOf(0) }
    Row(
        modifier.described(node.label()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (DateKind.hasDate(elements)) {
            OutlinedButton({ dialog = 1 }, ButtonDefaults.shapes(), enabled = enabled) {
                SymbolIcon("calendar_today", ButtonDefaults.IconSize)
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                Text(Dates.dateText(shown.toLocalDate(), elements, locale), maxLines = 1)
            }
        }
        if (DateKind.hasTime(elements)) {
            OutlinedButton({ dialog = 2 }, ButtonDefaults.shapes(), enabled = enabled) {
                SymbolIcon("schedule", ButtonDefaults.IconSize)
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                Text(Dates.timeText(shown.toLocalTime(), is24, locale), maxLines = 1)
            }
        }
    }
    when (dialog) {
        1 -> {
            val state = rememberDatePickerState(
                initialSelectedDateMillis = Dates.pickerMillis(shown.toLocalDate()),
                yearRange = Dates.pickerYears(shown.year),
                initialDisplayMode = DisplayMode.Picker,
            )
            DatePickerDialog(
                onDismissRequest = { dialog = 0 },
                confirmButton = {
                    TextButton({
                        state.selectedDateMillis?.let { set(Dates.fromPickerMillis(it), shown.toLocalTime()) }
                        dialog = 0
                    }) { Text(stringResource(android.R.string.ok)) }
                },
                dismissButton = {
                    TextButton({ dialog = 0 }) { Text(stringResource(android.R.string.cancel)) }
                },
            ) { DatePicker(state) }
        }
        2 -> {
            val state = rememberTimePickerState(shown.hour, shown.minute, is24)
            TimePickerDialog(
                onDismissRequest = { dialog = 0 },
                confirmButton = {
                    TextButton({
                        set(shown.toLocalDate(), LocalTime.of(state.hour, state.minute))
                        dialog = 0
                    }) { Text(stringResource(android.R.string.ok)) }
                },
                title = {},
                dismissButton = {
                    TextButton({ dialog = 0 }) { Text(stringResource(android.R.string.cancel)) }
                },
            ) { TimePicker(state) }
        }
    }
}
