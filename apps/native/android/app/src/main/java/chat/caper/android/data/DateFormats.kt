package chat.caper.android.data

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.chrono.IsoChronology
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeFormatterBuilder
import java.time.format.FormatStyle
import java.time.temporal.TemporalAccessor
import java.util.Locale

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
        DateOrder.Auto -> DateTimeFormatter.ofLocalizedDate(FormatStyle.SHORT).withLocale(locale)
        DateOrder.Mdy -> DateTimeFormatter.ofPattern("M/d/yy", locale)
        DateOrder.Dmy -> DateTimeFormatter.ofPattern("d/M/yy", locale)
        DateOrder.Ymd -> DateTimeFormatter.ofPattern("yyyy-MM-dd", locale)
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
    return DateTimeFormatter.ofPattern(pattern, locale).format(date)
}

private fun written(date: TemporalAccessor, order: DateOrder, locale: Locale, style: FormatStyle, dayFirst: String, monthFirst: String): String =
    when (order) {
        DateOrder.Auto -> DateTimeFormatter.ofLocalizedDate(style).withLocale(locale)
        DateOrder.Dmy -> DateTimeFormatter.ofPattern(dayFirst, locale)
        DateOrder.Mdy, DateOrder.Ymd -> DateTimeFormatter.ofPattern(monthFirst, locale)
    }.format(date)
