package chat.caper.android.data

import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test

class DateFormatsTest {
    private val day = LocalDate.of(2026, 11, 28)
    private val monday = LocalDate.of(2026, 11, 30)

    @Test fun `stored ids round-trip and anything else is automatic`() {
        DateOrder.entries.forEach { assertEquals(it, DateOrder.fromId(it.id)) }
        assertEquals(listOf("auto", "mdy", "dmy", "ymd"), DateOrder.entries.map { it.id })
        assertEquals(DateOrder.Auto, DateOrder.fromId(null))
        assertEquals(DateOrder.Auto, DateOrder.fromId("dd.mm"))
    }

    @Test fun `numeric dates follow the chosen order, and automatic follows the locale`() {
        assertEquals("11/28/26", numericDate(day, DateOrder.Mdy, Locale.UK))
        assertEquals("28/11/26", numericDate(day, DateOrder.Dmy, Locale.US))
        assertEquals("2026-11-28", numericDate(day, DateOrder.Ymd, Locale.US))
        assertEquals("11/28/26", numericDate(day, DateOrder.Auto, Locale.US))
        assertEquals(DateTimeFormatter.ofLocalizedDate(FormatStyle.SHORT).withLocale(Locale.GERMANY).format(day), numericDate(day, DateOrder.Auto, Locale.GERMANY))
    }

    @Test fun `automatic names the order the locale uses`() {
        assertEquals(DateOrder.Mdy, DateOrder.forLocale(Locale.US))
        assertEquals(DateOrder.Dmy, DateOrder.forLocale(Locale.UK))
        assertEquals(DateOrder.Dmy, DateOrder.forLocale(Locale.GERMANY))
        assertEquals(DateOrder.Ymd, DateOrder.forLocale(Locale.JAPAN))
        assertEquals(LocalDate.of(2026, 12, 31), dateFormatSample(day))
    }

    @Test fun `written dates put the day first only for day-month-year`() {
        assertEquals("Monday, 30 November 2026", fullDate(monday, DateOrder.Dmy, Locale.US))
        assertEquals("Monday, November 30, 2026", fullDate(monday, DateOrder.Mdy, Locale.UK))
        assertEquals("Monday, November 30, 2026", fullDate(monday, DateOrder.Ymd, Locale.US))
        assertEquals("30 Nov 2026", mediumDate(monday, DateOrder.Dmy, Locale.US))
        assertEquals("Nov 30, 2026", mediumDate(monday, DateOrder.Ymd, Locale.US))
        assertEquals("30 Nov", shortDate(monday, order = DateOrder.Dmy, locale = Locale.US))
        assertEquals("Nov 30", shortDate(monday, order = DateOrder.Auto, locale = Locale.US))
        assertEquals("Nov 30, 2026", shortDate(monday, withYear = true, order = DateOrder.Mdy, locale = Locale.US))
        // Names stay in the device language.
        assertEquals("Montag, 30 November 2026", fullDate(monday, DateOrder.Dmy, Locale.GERMANY))
    }
}
