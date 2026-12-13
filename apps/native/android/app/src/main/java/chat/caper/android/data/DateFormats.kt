package chat.caper.android.data

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import java.time.chrono.IsoChronology
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeFormatterBuilder
import java.time.format.FormatStyle
import java.time.temporal.TemporalAccessor
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap

// Parsing a pattern builds a new formatter; timeline rows format several
// times per recomposition. Formatters are immutable and thread-safe.
private val patternFormatters = ConcurrentHashMap<Pair<String, Locale>, DateTimeFormatter>()
private val localizedFormatters = ConcurrentHashMap<Pair<FormatStyle, Locale>, DateTimeFormatter>()

internal fun patternFormatter(pattern: String, locale: Locale): DateTimeFormatter =
    patternFormatters.getOrPut(pattern to locale) { DateTimeFormatter.ofPattern(pattern, locale) }

internal fun localizedFormatter(style: FormatStyle, locale: Locale): DateTimeFormatter =
    localizedFormatters.getOrPut(style to locale) { DateTimeFormatter.ofLocalizedDate(style).withLocale(locale) }

/** The reader's date order, the same values on every client. [Auto] follows the system locale. */
internal enum class DateOrder(val id: String, val label: String) {
    Auto("auto", "Automatic"),
    Mdy("mdy", "Month/Day/Year"),
    Dmy("dmy", "Day/Month/Year"),
    Ymd("ymd", "Year-Month-Day");

    companion object {
        fun fromId(id: String?): DateOrder = entries.firstOrNull { it.id == id } ?: Auto

        /** The order [Auto] resolves to: where the locale's short date puts its year, month and day. */
        fun forLocale(locale: Locale = Locale.getDefault()): DateOrder {
            val pattern = DateTimeFormatterBuilder.getLocalizedDateTimePattern(FormatStyle.SHORT, null, IsoChronology.INSTANCE, locale)
            val year = pattern.indexOf('y').let { if (it < 0) pattern.indexOf('u') else it }
            val month = pattern.indexOf('M').let { if (it < 0) pattern.indexOf('L') else it }
            val day = pattern.indexOf('d')
            return when {
                year in 0 until month -> Ymd
                day in 0 until month -> Dmy
                else -> Mdy
            }
        }
    }
}

/** Settings' example date, December 31 this year: day and month can't be mistaken for each other. */
internal fun dateFormatSample(today: java.time.LocalDate = java.time.LocalDate.now()): java.time.LocalDate =
    java.time.LocalDate.of(today.year, 12, 31)

/** This device's [DateOrder], saved like the theme and observable, so open screens redraw their dates when it changes. */
internal object DateFormatStore {
    private const val PREFS_NAME = "caper_theme_prefs"
    private const val PREF_KEY = "caper.dateFormat.v1"

    var order by mutableStateOf(DateOrder.Auto)
        private set
    private var initialized = false

    fun init(context: Context) {
        if (initialized) return
        initialized = true
        order = DateOrder.fromId(context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).getString(PREF_KEY, null))
    }

    fun select(context: Context, next: DateOrder) {
        order = next
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit().putString(PREF_KEY, next.id).apply()
    }
}

/** A numeric date: the locale's short date for [DateOrder.Auto], else "11/28/26", "28/11/26" or "2026-11-28". */
internal fun numericDate(date: TemporalAccessor, order: DateOrder = DateFormatStore.order, locale: Locale = Locale.getDefault()): String =
    when (order) {
        DateOrder.Auto -> localizedFormatter(FormatStyle.SHORT, locale)
        DateOrder.Mdy -> patternFormatter("M/d/yy", locale)
        DateOrder.Dmy -> patternFormatter("d/M/yy", locale)
        DateOrder.Ymd -> patternFormatter("yyyy-MM-dd", locale)
    }.format(date)

/** A full written date: the locale's for [DateOrder.Auto], else "Monday, 30 November 2026" (day first) or "Monday, November 30, 2026". */
internal fun fullDate(date: TemporalAccessor, order: DateOrder = DateFormatStore.order, locale: Locale = Locale.getDefault()): String =
    written(date, order, locale, FormatStyle.FULL, dayFirst = "EEEE, d MMMM yyyy", monthFirst = "EEEE, MMMM d, yyyy")

/** A medium written date: the locale's for [DateOrder.Auto], else "30 Nov 2026" (day first) or "Nov 30, 2026". */
internal fun mediumDate(date: TemporalAccessor, order: DateOrder = DateFormatStore.order, locale: Locale = Locale.getDefault()): String =
    written(date, order, locale, FormatStyle.MEDIUM, dayFirst = "d MMM yyyy", monthFirst = "MMM d, yyyy")

/** A short written date, "Nov 30" (or "Nov 30, 2026" [withYear]); day first ("30 Nov", "30 Nov 2026") for [DateOrder.Dmy]. */
internal fun shortDate(date: TemporalAccessor, withYear: Boolean = false, order: DateOrder = DateFormatStore.order, locale: Locale = Locale.getDefault()): String {
    val pattern = when {
        order == DateOrder.Dmy -> if (withYear) "d MMM yyyy" else "d MMM"
        else -> if (withYear) "MMM d, yyyy" else "MMM d"
    }
    return patternFormatter(pattern, locale).format(date)
}

private fun written(date: TemporalAccessor, order: DateOrder, locale: Locale, style: FormatStyle, dayFirst: String, monthFirst: String): String =
    when (order) {
        DateOrder.Auto -> localizedFormatter(style, locale)
        DateOrder.Dmy -> patternFormatter(dayFirst, locale)
        DateOrder.Mdy, DateOrder.Ymd -> patternFormatter(monthFirst, locale)
    }.format(date)

/** The reader's clock, the same values on every client. [Auto] follows the system's 12/24-hour setting. */
internal enum class TimeFormat(val id: String, val label: String) {
    Auto("auto", "Automatic"),
    H12("12h", "12-hour"),
    H24("24h", "24-hour");

    /** Whether this format writes 24-hour times; [Auto] takes the system's [system24] setting. */
    fun hour24(system24: Boolean): Boolean = when (this) {
        Auto -> system24
        H12 -> false
        H24 -> true
    }

    companion object {
        fun fromId(id: String?): TimeFormat = entries.firstOrNull { it.id == id } ?: Auto
    }
}

/** This device's [TimeFormat], saved next to the date format and observable, so open screens redraw their times when it changes. */
internal object TimeFormatStore {
    private const val PREFS_NAME = "caper_theme_prefs"
    private const val PREF_KEY = "caper.timeFormat.v1"

    var format by mutableStateOf(TimeFormat.Auto)
        private set
    /** The system's 24-hour setting as last read, for callers without a [Context]. */
    private var system24 = false
    private var initialized = false

    fun init(context: Context) {
        system24 = android.text.format.DateFormat.is24HourFormat(context)
        if (initialized) return
        initialized = true
        format = TimeFormat.fromId(context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).getString(PREF_KEY, null))
    }

    fun select(context: Context, next: TimeFormat) {
        format = next
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit().putString(PREF_KEY, next.id).apply()
    }

    /** Whether times are written 24-hour: the chosen format, and for [TimeFormat.Auto] the system's current setting. */
    fun hour24(context: Context): Boolean {
        system24 = android.text.format.DateFormat.is24HourFormat(context)
        return format.hour24(system24)
    }

    /** [hour24] with the system setting last read, for code without a [Context]. */
    fun hour24(): Boolean = format.hour24(system24)
}

/** App-wide 24-hour clock flag provided at the root so scrolling message rows skip per-row Settings.System IPC. */
internal val LocalHour24 = compositionLocalOf<Boolean?> { null }

/** [TimeFormatStore.hour24] for a composable: it redraws when the time format changes. */
@Composable internal fun rememberHour24(): Boolean {
    LocalHour24.current?.let { return it }
    val context = LocalContext.current
    val format = TimeFormatStore.format
    return remember(context, format) { TimeFormatStore.hour24(context) }
}

/** Settings' example time, 1:45 PM today: "1:45 PM" or "13:45" can't be mistaken. */
internal fun timeFormatSample(today: java.time.LocalDate = java.time.LocalDate.now()): java.time.LocalDateTime = today.atTime(13, 45)

/** A clock time: "1:45 PM" (locale AM/PM markers), or "13:45" when [hour24]. */
internal fun clockTime(time: TemporalAccessor, hour24: Boolean = TimeFormatStore.hour24(), locale: Locale = Locale.getDefault()): String =
    patternFormatter(if (hour24) "HH:mm" else "h:mm a", locale).format(time)

/** The narrow gutter time without AM/PM: "1:45", or "13:45" when [hour24]. */
internal fun shortClockTime(time: TemporalAccessor, hour24: Boolean = TimeFormatStore.hour24(), locale: Locale = Locale.getDefault()): String =
    patternFormatter(if (hour24) "HH:mm" else "h:mm", locale).format(time)
