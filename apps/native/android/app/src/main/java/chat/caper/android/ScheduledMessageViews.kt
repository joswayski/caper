package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.rememberHour24
import chat.caper.android.model.ConversationTimeZones
import chat.caper.android.model.ScheduledMessage
import chat.caper.android.ui.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

// The Schedule message dialog and the bar above the composer with its list
// (docs/media.md "Scheduled messages > Clients").

/** The current time, ticking each minute while [active] and started, for "It's 3:12 PM for Bob" and the dialog's earliest time. */
@Composable private fun rememberMinute(active: Boolean): Instant {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val covered = LocalSpaceGlowPaused.current
    var now by remember { mutableStateOf(Instant.now()) }
    LaunchedEffect(active, covered, lifecycle) {
        if (!active || covered) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                now = Instant.now()
                delay(60_000L - now.toEpochMilli() % 60_000L)
            }
        }
    }
    return now
}

/** Who a message here reaches and the zone choices are picked in, for the Schedule message dialog. */
private class ScheduleZones(val audience: ScheduleAudience, val theirs: Boolean, val own: ZoneId) {
    val picked: ZoneId get() = audience.recipientZone?.takeIf { theirs } ?: own
}

/** "It's 3:12 PM for Bob" and the Your time / Bob's time switch for a 1:1 DM across zones. */
@Composable private fun ScheduleAudienceHeader(zones: ScheduleZones, now: Instant, hour24: Boolean, setTheirs: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    val recipientZone = zones.audience.recipientZone ?: return
    val name = zones.audience.recipientName.orEmpty()
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("It’s ${scheduleClock(now.atZone(recipientZone), hour24)} for $name", color = TextMuted, fontSize = 12.sp)
        Row(Modifier.border(1.dp, Border, MaterialTheme.shapes.small).padding(2.dp).selectableGroup()) {
            listOf(false to "Your time", true to "$name’s time").forEach { (value, label) ->
                val selected = zones.theirs == value
                Box(Modifier.weight(1f).clip(ItemShape).background(if (selected) Text.copy(alpha = 0.09f) else Color.Transparent)
                    .selectable(selected, role = Role.RadioButton) { setTheirs(value) }
                    .heightIn(min = 36.dp).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
                    Text(label, color = if (selected) Text else TextMuted, fontSize = 13.sp, fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

/** Recessed card listing local delivery times for people in other time zones. */
@Composable private fun LocalTimesCard(at: Instant, zones: ScheduleZones, hour24: Boolean) {
    val audience = zones.audience
    val reference = zones.picked
    val entries: List<Pair<String, String>> = when {
        audience.recipientZone != null -> listOf(
            (if (zones.theirs) "Your time" else audience.recipientName.orEmpty()) to
                localTimeForOther(at, if (zones.theirs) zones.own else audience.recipientZone, reference, hour24)
        )
        audience.examples.isNotEmpty() -> audience.examples.map { example ->
            example.label to localTimeForOther(at, example.zone, reference, hour24)
        }
        else -> emptyList()
    }
    if (entries.isEmpty()) {
        audience.notice?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
        return
    }
    val heading = when {
        audience.recipientZone != null -> if (zones.theirs) "Your local time" else "Their local time"
        else -> "Local time for others"
    }
    val badge = if (audience.recipientZone == null && audience.otherZoneCount >= 2) "${audience.otherZoneCount} other time zones" else null
    val extra = if (audience.recipientZone == null) maxOf(0, audience.otherZoneCount - entries.size) else 0
    Column(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).border(1.dp, Border, MaterialTheme.shapes.small)
            .background(SurfaceConversation).padding(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text(heading, color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            badge?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
        }
        entries.forEach { (label, time) ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.weight(1f).padding(end = 12.dp), color = TextMuted, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(time, color = Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
            }
        }
        if (extra > 0) {
            Text("+$extra more ${if (extra == 1) "time zone" else "time zones"}", color = TextMuted, fontSize = 11.sp)
        }
    }
}

/**
 * Schedule message: the date and time dialog, in your zone or (in a one-to-one DM across offsets) the recipient's,
 * with their current time, the Your time / their time switch and who else it reaches. [choose] gets the moment and
 * the zone it was picked in. [initial] is Reschedule's current time. Without a [channelId] (a forward to several
 * conversations), no one's time zone is shown.
 */
@Composable internal fun ScheduleDialog(
    channelId: String?, viewModel: CaperViewModel, close: () -> Unit, choose: (Instant, String) -> Unit, initial: Instant? = null,
) {
    val hour24 = rememberHour24()
    var timeZones by remember(channelId) { mutableStateOf<ConversationTimeZones?>(null) }
    LaunchedEffect(channelId) { if (channelId != null) viewModel.conversationTimeZones(channelId)?.let { timeZones = it } }
    var theirs by remember(channelId) { mutableStateOf(false) }
    val now = rememberMinute(true)
    val own = ZoneId.systemDefault()
    val zones = ScheduleZones(scheduleAudience(timeZones, own, now), theirs, own)
    ScheduleTimeDialog(zones, hour24, initial, { theirs = it }, close) { at, zone -> close(); choose(at, zone) }
}

/**
 * A date (today to a year ahead) and a time in the picked zone, with a Local time for others card. It starts at
 * [initial] while that is still ahead, else the next whole hour, and never shows a past time: a choice that is not
 * after now moves to the next whole hour.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable private fun ScheduleTimeDialog(
    zones: ScheduleZones, hour24: Boolean, initial: Instant?, setTheirs: (Boolean) -> Unit,
    close: () -> Unit, choose: (Instant, String) -> Unit,
) {
    val now = rememberMinute(true)
    val zone = zones.picked
    // A wall clock, kept as the switch changes zones: the switch picks the zone these mean.
    val start = remember { scheduleDialogStart(initial, now, zone) }
    var date by remember { mutableStateOf(start.toLocalDate()) }
    var time by remember { mutableStateOf(start.toLocalTime()) }
    var pickingDate by remember { mutableStateOf(false) }
    var pickingTime by remember { mutableStateOf(false) }
    val at = ZonedDateTime.of(date, time, zone).toInstant()
    // After any change (date, time, zone or the clock passing it), a time that is not ahead moves to the next whole hour.
    LaunchedEffect(at, now, zone) {
        if (!at.isAfter(Instant.now())) nextWholeHour(Instant.now().atZone(zone)).let { date = it.toLocalDate(); time = it.toLocalTime() }
    }
    // A closed picker hands focus back to nothing, so no field keeps a focused look.
    val focusManager = LocalFocusManager.current
    LaunchedEffect(pickingDate, pickingTime) { if (!pickingDate && !pickingTime) focusManager.clearFocus() }
    val error = if (at.isAfter(now.plus(SCHEDULE_MAX_DAYS, ChronoUnit.DAYS))) "Schedule up to a year ahead." else null
    CaperDialog("Schedule message", close) {
        if (zones.audience.recipientZone != null) ScheduleAudienceHeader(zones, now, hour24, setTheirs)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                OutlinedButton({ pickingDate = true }, Modifier.fillMaxWidth().semantics { stateDescription = "Date" }, shape = MaterialTheme.shapes.small,
                    colors = neutralOutlinedButtonColors(), border = BorderStroke(1.dp, Border)) {
                    Text(chat.caper.android.data.localizedFormatter(FormatStyle.MEDIUM, java.util.Locale.getDefault()).format(date), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                // "Today", "Tomorrow", "In 4 days": the picked day from today, both in the picked zone.
                Text(dayHint(date, now.atZone(zone).toLocalDate()), Modifier.padding(start = 4.dp), color = TextMuted, fontSize = 12.sp)
            }
            OutlinedButton({ pickingTime = true }, Modifier.semantics { stateDescription = "Time" }, shape = MaterialTheme.shapes.small,
                colors = neutralOutlinedButtonColors(), border = BorderStroke(1.dp, Border)) {
                Text(scheduleClock(ZonedDateTime.of(date, time, zone), hour24), maxLines = 1)
            }
        }
        LocalTimesCard(at, zones, hour24)
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button({ choose(at, zone.id) }, enabled = error == null && at.isAfter(now), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Schedule message") }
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
        // Today in botanical green, as the desktop and web calendars' today dot; selection keeps Material's.
        val accent = CaperThemeStore.active.accentBright
        val colors = DatePickerDefaults.colors(todayContentColor = accent, todayDateBorderColor = accent)
        DatePickerDialog({ pickingDate = false }, colors = colors, confirmButton = {
            TextButton({
                state.selectedDateMillis?.let { date = Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate() }
                pickingDate = false
            }, colors = neutralTextButtonColors()) { Text("OK") }
        }, dismissButton = { TextButton({ pickingDate = false }, colors = neutralTextButtonColors()) { Text("Cancel") } }) {
            DatePicker(state, colors = colors)
        }
    }
    if (pickingTime) {
        val state = rememberTimePickerState(time.hour, time.minute, is24Hour = hour24)
        AlertDialog({ pickingTime = false }, confirmButton = {
            TextButton({ time = LocalTime.of(state.hour, state.minute); pickingTime = false }, colors = neutralTextButtonColors()) { Text("OK") }
        }, dismissButton = { TextButton({ pickingTime = false }, colors = neutralTextButtonColors()) { Text("Cancel") } },
            text = { TimePicker(state) }, containerColor = Surface, shape = DialogShape)
    }
}

/** The clock beside the composer's Send or the forward picker's Forward: opens Schedule message. */
@Composable internal fun ScheduleButton(channelId: String?, viewModel: CaperViewModel, enabled: Boolean, schedule: (Instant, String) -> Unit, modifier: Modifier = Modifier) {
    var open by remember(channelId) { mutableStateOf(false) }
    IconButton({ open = true }, modifier.size(48.dp), enabled = enabled) {
        Icon(painterResource(R.drawable.lucide_clock), "Schedule message", Modifier.size(20.dp), tint = if (enabled) TextMuted else TextMuted.copy(alpha = 0.45f))
    }
    if (open) ScheduleDialog(channelId, viewModel, { open = false }, schedule)
}

/**
 * Above a conversation's composer while it has pending or failed scheduled messages: the summary, and under it
 * their list, open when the conversation opens; the summary collapses and reopens it. Each row shows its reply or
 * forward, up to 100 characters of its text on two lines (or the file count), when it sends in your time or why it
 * was not sent, with Send now (asks first when a DM's recipient has Do Not Disturb on), Reschedule, and Edit (in place) and
 * Delete (asks first) as icon buttons. The text shows its formatting as a sent message does.
 */
@Composable internal fun ScheduledBar(items: List<ScheduledMessage>, state: ScheduledState, viewModel: CaperViewModel) {
    val channelId = items.firstOrNull()?.channelId
    val hour24 = rememberHour24()
    val now = rememberMinute(true)
    val zone = ZoneId.systemDefault()
    var open by rememberSaveable(channelId) { mutableStateOf(true) }
    // A message just scheduled from the composer shows in the open list (in place of a confirmation).
    var shownScheduled by rememberSaveable(channelId) { mutableIntStateOf(state.scheduledCount) }
    LaunchedEffect(state.scheduledCount) { if (state.scheduledCount != shownScheduled) { shownScheduled = state.scheduledCount; open = true } }
    var timeZones by remember(channelId) { mutableStateOf<ConversationTimeZones?>(null) }
    LaunchedEffect(channelId) { if (channelId != null) viewModel.conversationTimeZones(channelId)?.let { timeZones = it } }
    var editing by remember(channelId) { mutableStateOf<Pair<String, String>?>(null) }
    var deleting by remember(channelId) { mutableStateOf<ScheduledMessage?>(null) }
    var sending by remember(channelId) { mutableStateOf<ScheduledMessage?>(null) }
    val summary = scheduledSummary(items, zone, hour24, now) ?: return
    val paused = pausedRecipient(timeZones)
    val failed = items.any { it.status == "failed" }
    Column(Modifier.padding(bottom = 6.dp).fillMaxWidth().entrance(MOTION_FAST, dy = 4.dp).clip(MaterialTheme.shapes.small)
        .border(1.dp, Border, MaterialTheme.shapes.small).background(SurfaceConversation)) {
        Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = if (open) "Hide scheduled messages" else "Show scheduled messages") { open = !open }
            .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }
            .heightIn(min = 40.dp).padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(painterResource(R.drawable.lucide_clock), null, Modifier.size(16.dp), tint = if (failed) ErrorText else TextMuted)
            Text(summary, Modifier.weight(1f), color = if (failed) ErrorText else TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(painterResource(if (open) R.drawable.lucide_chevron_up else R.drawable.lucide_chevron_down), null, Modifier.size(16.dp), tint = TextMuted)
        }
        if (open) {
            val maxHeight = minOf(280, (LocalConfiguration.current.screenHeightDp * 0.35f).toInt()).dp
            Column(Modifier.fillMaxWidth().heightIn(max = maxHeight).entrance(MOTION_FAST, dy = 4.dp).verticalScroll(rememberScrollState())) {
                items.forEach { item ->
                    HorizontalDivider(color = Border)
                    val draft = editing?.takeIf { it.first == item.id }?.second
                    ScheduledRow(item, item.id in state.busy, draft, zone, hour24, now, viewModel,
                        sendNow = { if (paused != null) sending = item else viewModel.sendScheduledNow(item) },
                        edit = { editing = item.id to it }, stopEditing = { editing = null }, delete = { deleting = item })
                }
            }
        }
    }
    deleting?.let { item ->
        ConfirmDialog("Delete scheduled message?", deleteNotice(item, zone, hour24, now), "Delete", busy = false, close = { deleting = null }, focusCancel = true) {
            viewModel.deleteScheduled(item); deleting = null
        }
    }
    sending?.let { item ->
        val close = { sending = null }
        CaperDialog("Send now?", close) {
            Text(sendNowNotice(paused ?: timeZones?.recipient?.name.orEmpty(), item, zone, hour24, now), color = TextMuted)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(close, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
                Spacer(Modifier.width(8.dp))
                Button({ viewModel.sendScheduledNow(item); sending = null }, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Send now") }
            }
        }
    }
}

/** One scheduled message in the bar's list; [draft] is its text while Edit is open. */
@Composable private fun ScheduledRow(
    item: ScheduledMessage, busy: Boolean, draft: String?, zone: ZoneId, hour24: Boolean, now: Instant, viewModel: CaperViewModel,
    sendNow: () -> Unit, edit: (String) -> Unit, stopEditing: () -> Unit, delete: () -> Unit,
) {
    val save = { text: String -> if (text == item.text) stopEditing() else if (item.canSaveText(text)) viewModel.editScheduled(item, text, stopEditing) }
    Column(Modifier.fillMaxWidth().background(SurfaceRaised).padding(horizontal = 12.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        scheduledContext(item)?.let { Text(it, color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        if (draft != null) {
            val focus = remember { FocusRequester() }
            LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
            OutlinedTextField(draft, edit, Modifier.fillMaxWidth().focusRequester(focus).onPreviewKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) false
                else when (event.key) {
                    // A hardware Return saves (Shift+Return is a new line); an on-screen keyboard's types a new line.
                    Key.Enter, Key.NumPadEnter -> (!event.isShiftPressed && event.nativeKeyEvent.flags and android.view.KeyEvent.FLAG_SOFT_KEYBOARD == 0)
                        .also { if (it && !busy) save(draft) }
                    Key.Escape -> { stopEditing(); true }
                    else -> false
                }
            }, enabled = !busy, label = { Text("Scheduled message") }, minLines = 2, maxLines = 5, textStyle = LocalTextStyle.current.copy(fontSize = 14.sp))
        } else scheduledPreview(item)?.let { preview ->
            if (item.text.isBlank()) Text(preview, color = TextMuted, fontSize = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            else {
                // Formatted as sent messages are (bold, italic, strikethrough, underline, code, spoilers, quotes).
                var revealed by remember(item.id) { mutableStateOf(emptySet<Int>()) }
                val annotated = remember(preview, revealed) { messageText(preview, emptyList(), revealed = revealed) { revealed = revealed + it } }
                MessageLinkText(annotated, color = Text, fontSize = 14.sp, maxLines = 2)
            }
        }
        Text(scheduledRowWhen(item, zone, hour24, now), color = if (item.status == "failed") ErrorText else TextMuted, fontSize = 12.sp)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            if (draft != null) {
                TextButton(stopEditing, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
                Button({ save(draft) }, enabled = !busy && item.canSaveText(draft), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                    PendingLabel("Save", "Saving…", busy)
                }
            } else {
                TextButton(sendNow, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Send now") }
                var rescheduling by remember(item.id) { mutableStateOf(false) }
                TextButton({ rescheduling = true }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Reschedule") }
                if (rescheduling) ScheduleDialog(item.channelId, viewModel, { rescheduling = false },
                    { at, zone -> viewModel.rescheduleScheduled(item, at, zone) }, initial = runCatching { Instant.parse(item.sendAt) }.getOrNull())
                IconButton({ viewModel.dismissScheduledError(); edit(item.text) }, Modifier.size(40.dp), enabled = !busy) {
                    Icon(painterResource(R.drawable.lucide_pencil), "Edit", Modifier.size(16.dp), tint = if (busy) TextMuted.copy(alpha = 0.45f) else TextMuted)
                }
                IconButton(delete, Modifier.size(40.dp), enabled = !busy) {
                    Icon(painterResource(R.drawable.lucide_trash_2), "Delete", Modifier.size(16.dp), tint = if (busy) ErrorText.copy(alpha = 0.45f) else ErrorText)
                }
            }
        }
    }
}
