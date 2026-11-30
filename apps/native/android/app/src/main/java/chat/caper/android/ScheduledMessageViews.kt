package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.rememberHour24
import chat.caper.android.model.ConversationTimeZones
import chat.caper.android.model.ScheduledMessage
import chat.caper.android.ui.*
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import kotlinx.coroutines.delay

// The Schedule message menu, its Custom time dialog, the bar above the composer and the list it opens
// (docs/media.md "Scheduled messages > Clients").

/** The current time, ticking each minute while [active], for "It's 3:12 PM for Bob" and the presets. */
@Composable private fun rememberMinute(active: Boolean): Instant {
    var now by remember { mutableStateOf(Instant.now()) }
    LaunchedEffect(active) {
        while (active) {
            now = Instant.now()
            delay(60_000L - now.toEpochMilli() % 60_000L)
        }
    }
    return now
}

/**
 * "· 3:00 PM for Bob" beside a time picked in yours, or "· 9:00 AM for you" beside one picked in theirs; in a
 * channel, the time for up to [limit] people elsewhere: "3:00 PM for Bob · 6:00 AM for Dana".
 */
private fun otherZoneTime(at: Instant, audience: ScheduleAudience, theirs: Boolean, own: ZoneId, hour24: Boolean, limit: Int = 2): String? {
    val zone = audience.recipientZone
        ?: return audience.examples.take(limit).takeIf { it.isNotEmpty() }
            ?.joinToString(" · ") { (name, theirZone) -> "${scheduleClock(at.atZone(theirZone), hour24)} for $name" }
    return if (theirs) "${scheduleClock(at.atZone(own), hour24)} for you" else "${scheduleClock(at.atZone(zone), hour24)} for ${audience.recipientName}"
}

/** Who a message here reaches and the zone choices are picked in, shared by the menu and its dialog. */
private class ScheduleZones(val audience: ScheduleAudience, val theirs: Boolean, val own: ZoneId) {
    val picked: ZoneId get() = audience.recipientZone?.takeIf { theirs } ?: own
}

/** "It's 3:12 PM for Bob", the Your time / Bob's time switch, or the notice for readers across time zones. */
@Composable private fun ScheduleAudienceHeader(zones: ScheduleZones, now: Instant, hour24: Boolean, setTheirs: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    val audience = zones.audience
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        audience.recipientZone?.let { zone ->
            val name = audience.recipientName.orEmpty()
            Text("It's ${scheduleClock(now.atZone(zone), hour24)} for $name", color = TextMuted, fontSize = 12.sp)
            Row(Modifier.border(1.dp, Border, MaterialTheme.shapes.small).padding(2.dp).selectableGroup()) {
                listOf(false to "Your time", true to "$name's time").forEach { (value, label) ->
                    val selected = zones.theirs == value
                    Box(Modifier.clip(MaterialTheme.shapes.small).background(if (selected) Text.copy(alpha = 0.09f) else Color.Transparent)
                        .selectable(selected, role = Role.RadioButton) { setTheirs(value) }
                        .heightIn(min = 36.dp).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
                        Text(label, color = if (selected) Text else TextMuted, fontSize = 13.sp, fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        audience.notice?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
    }
}

/**
 * The Schedule message menu, anchored where it is placed: up to three presets and Custom time…, in your zone or (in
 * a one-to-one DM across offsets) the recipient's. [choose] gets the moment and the zone it was picked in.
 * [initial] seeds the Custom time dialog (Reschedule's current time). Without a [channelId] (a forward to several
 * conversations), no one's time zone is shown.
 */
@Composable internal fun ScheduleMenu(
    expanded: Boolean, dismiss: () -> Unit, channelId: String?, viewModel: CaperViewModel,
    choose: (Instant, String) -> Unit, initial: Instant? = null,
) {
    val hour24 = rememberHour24()
    var custom by remember { mutableStateOf(false) }
    var timeZones by remember(channelId) { mutableStateOf<ConversationTimeZones?>(null) }
    LaunchedEffect(channelId, expanded) { if (expanded && channelId != null) viewModel.conversationTimeZones(channelId)?.let { timeZones = it } }
    var theirs by remember(channelId) { mutableStateOf(false) }
    val now = rememberMinute(expanded || custom)
    val own = ZoneId.systemDefault()
    val zones = ScheduleZones(scheduleAudience(timeZones, own, now), theirs, own)
    DropdownMenu(expanded, dismiss, Modifier.widthIn(min = 260.dp, max = 340.dp), containerColor = SurfaceRaised,
        shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
        Text("Schedule message", Modifier.padding(horizontal = 12.dp, vertical = 10.dp).semantics { heading() }, fontSize = 13.sp, fontWeight = FontWeight.Bold)
        if (zones.audience.recipientZone != null || zones.audience.notice != null)
            ScheduleAudienceHeader(zones, now, hour24, { theirs = it }, Modifier.padding(start = 12.dp, end = 12.dp, bottom = 6.dp))
        schedulePresets(now.atZone(zones.picked), hour24).forEach { preset ->
            val other = otherZoneTime(preset.at.toInstant(), zones.audience, theirs, own, hour24)
            DropdownMenuItem(text = {
                Text(buildAnnotatedString {
                    append(preset.label)
                    other?.let { withStyle(SpanStyle(color = TextMuted)) { append(" · $it") } }
                }, fontSize = 13.sp)
            }, onClick = { dismiss(); choose(preset.at.toInstant(), zones.picked.id) })
        }
        DropdownMenuItem(text = { Text("Custom time…", fontSize = 13.sp) }, onClick = { dismiss(); custom = true })
    }
    if (custom) ScheduleTimeDialog(zones, hour24, initial, { theirs = it }, { custom = false }) { at, zone -> custom = false; choose(at, zone) }
}

/**
 * Custom time…: a date (today to 120 days ahead) and a time in the picked zone, subtitled with that zone's long name.
 * A past time is refused in place.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable private fun ScheduleTimeDialog(
    zones: ScheduleZones, hour24: Boolean, initial: Instant?, setTheirs: (Boolean) -> Unit,
    close: () -> Unit, choose: (Instant, String) -> Unit,
) {
    val now = rememberMinute(true)
    val zone = zones.picked
    // A wall clock, kept as the switch changes zones: the switch picks the zone these mean.
    val start = remember {
        initial?.atZone(zone) ?: now.atZone(zone).plusHours(1).truncatedTo(ChronoUnit.HOURS)
    }
    var date by remember { mutableStateOf(start.toLocalDate()) }
    var time by remember { mutableStateOf(start.toLocalTime().truncatedTo(ChronoUnit.MINUTES)) }
    var pickingDate by remember { mutableStateOf(false) }
    var pickingTime by remember { mutableStateOf(false) }
    val at = ZonedDateTime.of(date, time, zone).toInstant()
    val error = when {
        at.isBefore(now) -> "Pick a time in the future."
        at.isAfter(now.plus(SCHEDULE_MAX_DAYS, ChronoUnit.DAYS)) -> "Schedule up to 120 days ahead."
        else -> null
    }
    CaperDialog("Schedule message", close, description = "Time zone: ${zoneLongName(zone)}") {
        if (zones.audience.recipientZone != null || zones.audience.notice != null) ScheduleAudienceHeader(zones, now, hour24, setTheirs)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton({ pickingDate = true }, Modifier.weight(1f).semantics { stateDescription = "Date" }, shape = MaterialTheme.shapes.small,
                colors = neutralOutlinedButtonColors(), border = BorderStroke(1.dp, Border)) {
                Text(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).format(date), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            OutlinedButton({ pickingTime = true }, Modifier.semantics { stateDescription = "Time" }, shape = MaterialTheme.shapes.small,
                colors = neutralOutlinedButtonColors(), border = BorderStroke(1.dp, Border)) {
                Text(scheduleClock(ZonedDateTime.of(date, time, zone), hour24), maxLines = 1)
            }
        }
        otherZoneTime(at, zones.audience, zones.theirs, zones.own, hour24, limit = 3)?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button({ choose(at, zone.id) }, enabled = error == null, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Schedule message") }
        }
    }
    if (pickingDate) {
        // The picker's days are UTC midnights; today and the last day are the picked zone's.
        val today = now.atZone(zone).toLocalDate()
        val last = today.plusDays(SCHEDULE_MAX_DAYS)
        fun millis(day: LocalDate) = day.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
        val state = rememberDatePickerState(initialSelectedDateMillis = millis(date), selectableDates = object : SelectableDates {
            override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis in millis(today)..millis(last)
            override fun isSelectableYear(year: Int) = year in today.year..last.year
        })
        DatePickerDialog({ pickingDate = false }, confirmButton = {
            TextButton({
                state.selectedDateMillis?.let { date = Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate() }
                pickingDate = false
            }, colors = neutralTextButtonColors()) { Text("OK") }
        }, dismissButton = { TextButton({ pickingDate = false }, colors = neutralTextButtonColors()) { Text("Cancel") } }) {
            DatePicker(state)
        }
    }
    if (pickingTime) {
        val state = rememberTimePickerState(time.hour, time.minute, is24Hour = hour24)
        AlertDialog({ pickingTime = false }, confirmButton = {
            TextButton({ time = LocalTime.of(state.hour, state.minute); pickingTime = false }, colors = neutralTextButtonColors()) { Text("OK") }
        }, dismissButton = { TextButton({ pickingTime = false }, colors = neutralTextButtonColors()) { Text("Cancel") } },
            text = { TimePicker(state) }, containerColor = Surface, shape = MaterialTheme.shapes.small)
    }
}

/** The clock beside the composer's Send or the forward picker's Forward: opens Schedule message. */
@Composable internal fun ScheduleButton(channelId: String?, viewModel: CaperViewModel, enabled: Boolean, schedule: (Instant, String) -> Unit, modifier: Modifier = Modifier) {
    var open by remember(channelId) { mutableStateOf(false) }
    Box(modifier) {
        IconButton({ open = true }, Modifier.size(48.dp), enabled = enabled) {
            Icon(painterResource(R.drawable.lucide_clock), "Schedule message", Modifier.size(20.dp), tint = TextMuted)
        }
        ScheduleMenu(open, { open = false }, channelId, viewModel, schedule)
    }
}

/** Above a conversation's composer while it has pending or failed scheduled messages; opens their list. */
@Composable internal fun ScheduledBar(items: List<ScheduledMessage>, open: () -> Unit) {
    val hour24 = rememberHour24()
    val summary = scheduledSummary(items, ZoneId.systemDefault(), hour24, rememberMinute(true)) ?: return
    val failed = items.any { it.status == "failed" }
    Row(Modifier.padding(bottom = 6.dp).fillMaxWidth().entrance(MOTION_FAST, dy = 4.dp).clip(MaterialTheme.shapes.small)
        .border(1.dp, Border, MaterialTheme.shapes.small).background(SurfaceConversation)
        .clickable(role = Role.Button, onClickLabel = "Show scheduled messages", onClick = open)
        .heightIn(min = 40.dp).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(painterResource(R.drawable.lucide_clock), null, Modifier.size(16.dp), tint = if (failed) ErrorText else TextMuted)
        Text(summary, Modifier.weight(1f), color = if (failed) ErrorText else TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Icon(painterResource(R.drawable.lucide_chevron_right), null, Modifier.size(16.dp), tint = TextMuted)
    }
}

/**
 * A conversation's scheduled messages: each one's reply or forward, text (or file count), when it sends in your time,
 * or why it was not sent, with Send now, Reschedule, Edit (plain messages, into the empty composer) and Delete (asks first).
 */
@Composable internal fun ScheduledMessagesDialog(items: List<ScheduledMessage>, state: ScheduledState, viewModel: CaperViewModel, composerEmpty: Boolean, close: () -> Unit) {
    // The last one sent, deleted or edited elsewhere: nothing left to show.
    LaunchedEffect(items.isEmpty()) { if (items.isEmpty()) close() }
    val hour24 = rememberHour24()
    val now = rememberMinute(true)
    var deleting by remember { mutableStateOf<ScheduledMessage?>(null) }
    CaperDialog("Scheduled messages", close) {
        state.error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        if (!composerEmpty && items.any { it.editable() }) Text("Clear your current draft to edit a message.", color = TextMuted, fontSize = 12.sp)
        items.forEachIndexed { index, item ->
            if (index > 0) HorizontalDivider(color = Border)
            val busy = item.id in state.busy
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                scheduledContext(item)?.let { Text(it, color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                scheduledPreview(item)?.let { Text(it, color = if (item.text.isBlank()) TextMuted else Text, fontSize = 14.sp, maxLines = 4, overflow = TextOverflow.Ellipsis) }
                Text(scheduledRowWhen(item, ZoneId.systemDefault(), hour24, now), color = if (item.status == "failed") ErrorText else TextMuted, fontSize = 12.sp)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton({ viewModel.sendScheduledNow(item) }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Send now") }
                    var rescheduling by remember(item.id) { mutableStateOf(false) }
                    Box {
                        TextButton({ rescheduling = true }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Reschedule") }
                        ScheduleMenu(rescheduling, { rescheduling = false }, item.channelId, viewModel,
                            { at, zone -> viewModel.rescheduleScheduled(item, at, zone) }, initial = runCatching { Instant.parse(item.sendAt) }.getOrNull())
                    }
                    if (item.editable()) TextButton({ viewModel.editScheduled(item); close() }, Modifier.semantics {
                        if (!composerEmpty) stateDescription = "Clear your current draft to edit this message."
                    }, enabled = !busy && composerEmpty, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Edit") }
                    TextButton({ deleting = item }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors(ErrorText)) { Text("Delete") }
                }
            }
        }
    }
    deleting?.let { item ->
        ConfirmDialog("Delete scheduled message?", "It won’t be sent.", "Delete", busy = false, close = { deleting = null }, focusCancel = true) {
            viewModel.deleteScheduled(item); deleting = null
        }
    }
}
