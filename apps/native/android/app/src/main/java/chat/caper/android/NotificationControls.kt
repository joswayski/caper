package chat.caper.android

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.data.*
import chat.caper.android.model.AppUiState
import chat.caper.android.model.NotificationOverride
import chat.caper.android.model.NotificationSettings
import chat.caper.android.push.PushRegistration
import chat.caper.android.ui.*
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Which part of an options menu shows: its own items, the notification levels, or the mute choices. */
internal enum class NotificationMenuPage { Main, Level, Mute }

/** The current time, advanced when the next mute ends so muted rows brighten on time. */
@Composable internal fun rememberMuteClock(settings: NotificationSettings?): Instant {
    var now by remember { mutableStateOf(Instant.now()) }
    LaunchedEffect(settings, now) {
        val end = settings?.nextMuteEnd(now) ?: return@LaunchedEffect
        delay((Duration.between(Instant.now(), end).toMillis() + 500).coerceAtLeast(0))
        now = Instant.now()
    }
    return now
}

/** The bell-slash beside a muted space, channel or DM; the row itself says "Muted" to accessibility. */
@Composable internal fun MutedBell(modifier: Modifier = Modifier) =
    Icon(painterResource(R.drawable.lucide_bell_off), null, modifier.size(14.dp), tint = TextMuted)

/** A failed notification save, beside the control that made it. */
@Composable internal fun NotificationSaveError(error: String?, modifier: Modifier = Modifier, dismiss: () -> Unit) {
    if (error == null) return
    Row(modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }, verticalAlignment = Alignment.CenterVertically) {
        Text(error, Modifier.weight(1f), color = ErrorText, fontSize = 11.sp)
        val interactions = remember { MutableInteractionSource() }
        IconButton(dismiss, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Dismiss", Modifier.size(14.dp).iconMotion(IconMotion.Close, interactions), tint = TextMuted) }
    }
}

@Composable private fun MenuLabel(label: String, detail: String?, fontSize: TextUnit) = Column {
    Text(label, fontSize = fontSize)
    detail?.let { Text(it, color = TextMuted, fontSize = 11.sp) }
}

@Composable private fun MenuIcon(icon: Int, modifier: Modifier = Modifier) = Icon(painterResource(icon), null, modifier.size(16.dp))

/**
 * A menu item's leading (or trailing) icon, small and in the menu's muted icon color (which dims
 * with a disabled item); [tint] is ErrorText for destructive items.
 */
@Composable internal fun MenuItemIcon(icon: Int, tint: Color? = null) = Icon(painterResource(icon), null, Modifier.size(18.dp), tint = tint ?: LocalContentColor.current)

/**
 * [label] above an icon-only button on long press (or mouse hover), Material's plain tooltip dressed
 * as web's: the raised surface in a hairline ring, 14sp semibold, and a 10×5 caret at the anchor's
 * center (Material flips it below and clamps it to the window). The button keeps its own content
 * description; the tooltip never takes focus, so the keyboard stays up.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun LabelTooltip(label: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) = TooltipBox(
    TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Above, 8.dp),
    tooltip = {
        PlainTooltip(
            // The hairline sits just outside the body, under its fill, so the caret's fill covers it where they join.
            Modifier.drawBehind {
                val ring = 1.dp.toPx()
                drawRoundRect(Border, Offset(-ring, -ring), Size(size.width + 2 * ring, size.height + 2 * ring), CornerRadius(RadiusItem.toPx() + ring))
            },
            caretShape = TooltipDefaults.caretShape(DpSize(10.dp, 5.dp)),
            maxWidth = 280.dp, shape = ItemShape, contentColor = Text, containerColor = SurfaceRaised, shadowElevation = 8.dp,
        ) { Text(label, Modifier.padding(horizontal = 2.dp, vertical = 2.dp), fontSize = 14.sp, fontWeight = FontWeight.SemiBold) }
    },
    state = rememberTooltipState(),
    modifier = modifier,
    focusable = false,
    content = content,
)

/** A checkable menu item's mark: a check when on, an empty slot when off, so labels stay aligned. */
@Composable internal fun MenuCheck(checked: Boolean) = if (checked) MenuItemIcon(R.drawable.lucide_check, Text) else Spacer(Modifier.size(18.dp))

@Composable private fun MenuBack(title: String, fontSize: TextUnit, back: () -> Unit) = DropdownMenuItem(
    text = { Text(title, fontSize = fontSize, fontWeight = FontWeight.Bold) }, onClick = back,
    leadingIcon = { Icon(painterResource(R.drawable.lucide_arrow_right), "Back", Modifier.size(18.dp).graphicsLayer { rotationZ = 180f }) },
)

@Composable private fun MutePage(title: String, fontSize: TextUnit, choose: (MutePreset) -> Unit, enabled: Boolean = true, back: () -> Unit) {
    MenuBack(title, fontSize, back)
    MutePreset.entries.forEach { preset ->
        DropdownMenuItem(text = { Text(preset.label, fontSize = fontSize) }, onClick = { choose(preset) }, enabled = enabled,
            leadingIcon = { MenuItemIcon(if (preset == MutePreset.Forever) R.drawable.lucide_bell_off else R.drawable.lucide_clock) })
    }
}

/**
 * A space or channel menu: [before] and [after] (its own items) around Notifications and
 * Mute, or the level or mute choices while [page] shows them. Choosing one closes the menu.
 * [inherited] is what Default means, and null while settings load. A channel in a muted
 * space ([spaceMuted]) says so and keeps its own mute choices.
 */
@Composable internal fun ScopeMenuContent(
    page: NotificationMenuPage,
    showPage: (NotificationMenuPage) -> Unit,
    noun: String,
    override: NotificationOverride?,
    inherited: String?,
    change: (OverrideChange) -> Unit,
    close: () -> Unit,
    saving: Boolean = false,
    spaceMuted: Boolean = false,
    fontSize: TextUnit = TextUnit.Unspecified,
    before: @Composable () -> Unit = {},
    after: @Composable () -> Unit = {},
) {
    val choose = { next: OverrideChange -> close(); change(next) }
    when (page) {
        NotificationMenuPage.Main -> {
            before()
            val enabled = inherited != null && !saving
            if (noun == "space") {
                listOf(null to "Default (account)", true to "On", false to "Off").forEach { (value, label) ->
                    val current = override?.voiceStarted == value
                    DropdownMenuItem(text = { Text("Voice call alerts: $label", fontSize = fontSize) },
                        onClick = { choose(OverrideChange.VoiceStarted(value)) }, enabled = enabled,
                        modifier = Modifier.semantics { selected = current },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_bell_ring) }, trailingIcon = { MenuCheck(current) })
                }
            }
            DropdownMenuItem(
                text = { MenuLabel("Notifications", inherited?.let { override?.level?.let(::overrideLevelLabel) ?: defaultLevelLabel(it) }, fontSize) },
                onClick = { showPage(NotificationMenuPage.Level) }, enabled = enabled,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell) }, trailingIcon = { MenuItemIcon(R.drawable.lucide_chevron_right) },
            )
            val muted = muteLabel(override?.mutedUntil, Instant.now())
            if (muted != null) DropdownMenuItem(
                text = { MenuLabel("Unmute $noun", muted, fontSize) }, onClick = { choose(OverrideChange.Mute(null)) }, enabled = enabled,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell) },
            ) else DropdownMenuItem(
                text = { Text("Mute $noun", fontSize = fontSize) }, onClick = { showPage(NotificationMenuPage.Mute) }, enabled = enabled,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell_off) }, trailingIcon = { MenuItemIcon(R.drawable.lucide_chevron_right) },
            )
            if (spaceMuted) DropdownMenuItem(text = { Text("Muted with the space", fontSize = fontSize) }, onClick = {}, enabled = false,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell_off) })
            if (noun == "space") {
                // Synced like voice starts; turning it off resets the field (null).
                val hiding = override?.hideMutedChannels == true
                DropdownMenuItem(
                    text = { Text("Hide muted channels", fontSize = fontSize) },
                    onClick = { choose(OverrideChange.HideMutedChannels(if (hiding) null else true)) }, enabled = enabled,
                    modifier = Modifier.semantics { toggleableState = ToggleableState(hiding) },
                    leadingIcon = { MenuItemIcon(R.drawable.lucide_eye_off) }, trailingIcon = { MenuCheck(hiding) },
                )
            }
            after()
        }
        NotificationMenuPage.Level -> {
            MenuBack("Notifications", fontSize) { showPage(NotificationMenuPage.Main) }
            val choices = listOf<Pair<String?, String>>(null to defaultLevelLabel(inherited ?: LEVEL_ALL)) + overrideLevelOptions
            choices.forEach { (value, label) ->
                val current = override?.level == value
                DropdownMenuItem(
                    text = { Text(label, fontSize = fontSize) }, onClick = { choose(OverrideChange.Level(value)) },
                    modifier = Modifier.semantics { selected = current }, leadingIcon = { RadioButton(current, null) },
                    enabled = inherited != null && !saving,
                )
            }
        }
        NotificationMenuPage.Mute -> MutePage("Mute $noun", fontSize, { choose(OverrideChange.Mute(it.mutedUntil(Instant.now()))) }, inherited != null && !saving) {
            showPage(NotificationMenuPage.Main)
        }
    }
}

/**
 * A DM row's options: notifications on or off, and mute; a group's adds [leaveGroup]. [override] is null when none is set;
 * [loaded] is false while settings load.
 */
@Composable internal fun DirectOptionsMenu(
    expanded: Boolean,
    dismiss: () -> Unit,
    override: NotificationOverride?,
    loaded: Boolean,
    leaveGroup: (() -> Unit)? = null,
    change: (OverrideChange) -> Unit,
) {
    var page by remember { mutableStateOf(NotificationMenuPage.Main) }
    val close = { page = NotificationMenuPage.Main; dismiss() }
    val choose = { next: OverrideChange -> close(); change(next) }
    DropdownMenu(expanded, close, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
        if (page == NotificationMenuPage.Mute) MutePage("Mute conversation", 13.sp, { choose(OverrideChange.Mute(it.mutedUntil(Instant.now()))) }, loaded) {
            page = NotificationMenuPage.Main
        } else {
            val off = override?.level == LEVEL_NOTHING
            val muted = muteLabel(override?.mutedUntil, Instant.now())
            // A mute already silences all but @mentions, so a muted DM only offers turning notifications back on.
            if (off || muted == null) DropdownMenuItem(
                text = { Text(if (off) "Turn on notifications" else "Turn off notifications", fontSize = 13.sp) },
                onClick = { choose(OverrideChange.Level(if (off) null else LEVEL_NOTHING)) }, enabled = loaded,
                leadingIcon = { MenuItemIcon(if (off) R.drawable.lucide_bell else R.drawable.lucide_bell_off) },
            )
            if (muted != null) DropdownMenuItem(
                text = { MenuLabel("Unmute conversation", muted, 13.sp) }, onClick = { choose(OverrideChange.Mute(null)) }, enabled = loaded,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell) },
            ) else DropdownMenuItem(
                text = { Text("Mute conversation", fontSize = 13.sp) }, onClick = { page = NotificationMenuPage.Mute }, enabled = loaded,
                leadingIcon = { MenuItemIcon(R.drawable.lucide_bell_off) }, trailingIcon = { MenuItemIcon(R.drawable.lucide_chevron_right) },
            )
            if (leaveGroup != null) DropdownMenuItem(
                text = { Text("Leave group", fontSize = 13.sp) }, onClick = { close(); leaveGroup() },
                leadingIcon = { MenuItemIcon(R.drawable.lucide_log_out) },
            )
        }
    }
}

/** A settings sub-label: quieter than its section's title (web's Notifications and Privacy). */
@Composable internal fun SettingLabel(text: String) = Text(text, Modifier.semantics { heading() }, color = TextMuted, fontWeight = FontWeight.Bold, fontSize = 12.sp)

@Composable private fun SettingChoices(title: String, options: List<Pair<String, String>>, selected: String?, enabled: Boolean, choose: (String) -> Unit, note: String? = null) {
    SettingLabel(title)
    if (note != null) Text(note, Modifier.padding(horizontal = 4.dp, vertical = 2.dp), color = TextMuted, fontSize = 12.sp)
    Column(Modifier.selectableGroup()) {
        options.forEach { (value, label) ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small).selectable(selected == value, enabled = enabled, role = Role.RadioButton) {
                    if (selected != value) choose(value)
                }.padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected == value, null, enabled = enabled)
                Spacer(Modifier.width(8.dp))
                Text(label, fontSize = 13.sp)
            }
        }
    }
}

/**
 * Settings → Notifications: Do Not Disturb, the account level and, when this build has Firebase and
 * the server offers FCM, "Send to this phone" and this phone's on/off switch. Push is on by
 * default (opening the app turns it on, asking once on Android 13+); turning the switch off
 * here is remembered for the account.
 */
@Composable internal fun NotificationSettingsSection(state: AppUiState, viewModel: CaperViewModel) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val account = state.account?.id
    var pushAvailable by remember(account) { mutableStateOf(false) }
    var pushEnabled by remember(account) { mutableStateOf(false) }
    var pushWorking by remember(account) { mutableStateOf(false) }
    var pushError by remember(account) { mutableStateOf<String?>(null) }
    var pushRequestEpoch by remember { mutableLongStateOf(-1L) }
    val enablePush = {
        pushWorking = true
        viewModel.enablePush { error ->
            scope.launch {
                pushEnabled = PushRegistration.isEnabled(context)
                pushWorking = false
                pushError = error
            }
        }
    }
    val pushPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (pushRequestEpoch == viewModel.accountEpoch) {
            if (granted) enablePush() else pushError = "Notification permission was denied. You can allow it in Android settings."
        }
    }
    LaunchedEffect(account) {
        viewModel.refreshNotificationSettings()
        pushEnabled = PushRegistration.isEnabled(context)
        if (BuildConfig.FIREBASE_ENABLED && account != null) pushAvailable = viewModel.canEnablePush()
    }
    val settings = state.notificationSettings
    // Do Not Disturb overrides these while on; they still save for when it ends.
    val pausedNote = if (rememberDndLabel(settings?.pausedUntil) != null) DND_PAUSED_NOTE else null
    DoNotDisturbGroup(state, viewModel)
    HorizontalDivider(color = Border)
    SettingChoices("Notify me about", accountLevelOptions, settings?.level, settings != null, viewModel::setNotificationLevel, pausedNote)
    NotificationSaveError(state.notificationErrors[ACCOUNT_LEVEL_KEY]) { viewModel.dismissNotificationError(ACCOUNT_LEVEL_KEY) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Checkbox(settings?.voiceStarted ?: true, viewModel::setVoiceStartedNotifications,
            Modifier.semantics { contentDescription = "When a voice call starts in a space" },
            enabled = settings != null)
        Text("When a voice call starts in a space", fontSize = 13.sp)
    }
    if (pausedNote != null) Text(pausedNote, Modifier.padding(start = 48.dp), color = TextMuted, fontSize = 12.sp)
    NotificationSaveError(state.notificationErrors[VOICE_KEY]) { viewModel.dismissNotificationError(VOICE_KEY) }
    if (settings == null) {
        val error = state.notificationSettingsError
        Text(error ?: "Loading…", color = if (error != null) ErrorText else TextMuted, fontSize = 12.sp)
        if (error != null) TextButton(viewModel::refreshNotificationSettings, shape = MaterialTheme.shapes.small) { Text("Retry") }
    }
    if (!pushAvailable) return
    SettingChoices("Send to this phone", mobileOptions, settings?.mobile, settings != null, viewModel::setMobileNotifications)
    NotificationSaveError(state.notificationErrors[MOBILE_KEY]) { viewModel.dismissNotificationError(MOBILE_KEY) }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small).toggleable(pushEnabled, enabled = !pushWorking, role = Role.Switch) {
            pushError = null
            if (pushEnabled) { pushWorking = true; viewModel.disablePush { pushWorking = false; pushEnabled = false } }
            else if (Build.VERSION.SDK_INT >= 33) {
                pushRequestEpoch = viewModel.accountEpoch
                pushPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            } else enablePush()
        }.padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Notifications on this phone", Modifier.weight(1f), fontSize = 13.sp)
        Switch(pushEnabled, null, enabled = !pushWorking, colors = caperSwitchColors())
    }
    pushError?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
}

/**
 * Do Not Disturb's end label (`Until 3:45 PM`, `Until you turn it off`), or null while it is off.
 * It turns off by itself at the end, and the day words follow local midnight.
 */
@Composable internal fun rememberDndLabel(pausedUntil: String?): String? {
    // The chosen time format, as message times use it.
    val hour24 = rememberHour24()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var now by remember { mutableStateOf(Instant.now()) }
    LaunchedEffect(pausedUntil, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                now = Instant.now()
                val end = dndEnd(pausedUntil)?.takeIf { it.isAfter(now) } ?: break
                val zone = ZoneId.systemDefault()
                val midnight = now.atZone(zone).toLocalDate().plusDays(1).atStartOfDay(zone).toInstant()
                delay((Duration.between(Instant.now(), minOf(end, midnight)).toMillis() + 500).coerceAtLeast(0))
            }
        }
    }
    return dndEndLabel(pausedUntil, now, hour24 = hour24)
}

/** Under the settings Do Not Disturb overrides while it is on. */
internal const val DND_PAUSED_NOTE = "Paused while Do Not Disturb is on."

/** Settings → Notifications' first group: Do Not Disturb toggle switch (the only way to turn it off here), and timed presets only while off. */
@Composable private fun DoNotDisturbGroup(state: AppUiState, viewModel: CaperViewModel) {
    val settings = state.notificationSettings
    val label = rememberDndLabel(settings?.pausedUntil)
    val on = label != null
    // Not while saving: a change then waits its turn, and dimming the group flashes it.
    val enabled = settings != null
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(MaterialTheme.shapes.small)
            .toggleable(value = on, enabled = enabled, role = Role.Switch) { next ->
                viewModel.setDoNotDisturb(if (next) DndPreset.Forever.pausedUntil(Instant.now()) else null)
            }
            .padding(horizontal = 4.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Do Not Disturb", color = if (enabled) Text else TextMuted, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            Text(
                if (label == null) "Pause notifications across all your devices." else "On · $label",
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = if (on && enabled) Text else TextMuted,
                fontSize = 12.sp,
            )
        }
        Spacer(Modifier.width(12.dp))
        Switch(checked = on, onCheckedChange = null, enabled = enabled)
    }
    Column {
        if (on) {
            Text("Notifications are paused across your devices.", Modifier.padding(horizontal = 4.dp, vertical = 6.dp), color = TextMuted, fontSize = 12.sp)
        } else {
            DndPreset.entries.filter { it != DndPreset.Forever }.forEach { preset ->
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                        .clickable(enabled = enabled, role = Role.Button) { viewModel.setDoNotDisturb(preset.pausedUntil(Instant.now())) }
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    MenuIcon(R.drawable.lucide_moon, Modifier.graphicsLayer { alpha = if (enabled) 1f else .5f })
                    Spacer(Modifier.width(10.dp))
                    Text(preset.label, color = if (enabled) Text else TextMuted, fontSize = 13.sp)
                }
            }
        }
    }
    NotificationSaveError(state.notificationErrors[PAUSE_KEY]) { viewModel.dismissNotificationError(PAUSE_KEY) }
}

/** The color of an offline presence dot: solid, in the theme's muted text color. */
internal val OfflineDot: Color get() = CaperThemeStore.active.textMuted

/** The small mark beside a status in the account menu: the same dot or moon others see on your avatar. */
@Composable private fun StatusMark(status: OwnStatus) {
    val color = when (status) {
        OwnStatus.Online -> CaperGreen
        OwnStatus.Idle -> Idle
        OwnStatus.Invisible -> OfflineDot
        OwnStatus.DoNotDisturb -> null
    }
    if (color == null) MenuItemIcon(R.drawable.lucide_moon)
    else Box(Modifier.size(18.dp), contentAlignment = Alignment.Center) { Box(Modifier.size(10.dp).clip(CircleShape).background(color)) }
}

/**
 * The account menu opened from your avatar in [AccountBar], like Discord's: a "Status" heading,
 * Online, Idle and Invisible, a divider, then Do Not Disturb (its durations fold out under it),
 * with a check on the current one, then a divider and "Edit profile…". A choice shows at once, saves presence and
 * Do Not Disturb together, and closes the menu once saved; a failed save puts the status back
 * and says so here.
 */
@Composable internal fun ProfileStatusMenu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    state: AppUiState,
    viewModel: CaperViewModel,
    onEditProfile: () -> Unit,
) {
    state.account ?: return
    val settings = state.notificationSettings
    val dndLabel = rememberDndLabel(settings?.pausedUntil)
    val current = settings?.let { ownStatus(it.presence, dndLabel != null) }
    // Not while saving: a change then waits its turn, and dimming the group flashes it.
    val enabled = settings != null
    var dndOpen by remember(expanded) { mutableStateOf(false) }
    val close = { viewModel.dismissNotificationError(STATUS_KEY); onDismiss() }
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = close,
        modifier = Modifier.widthIn(min = 240.dp),
        containerColor = SurfaceRaised,
        shape = PopoverShape,
        border = BorderStroke(1.dp, Border),
    ) {
        val choose = { presence: String, pausedUntil: String? -> viewModel.setStatus(presence, pausedUntil) { onDismiss() } }
        Text(
            "Status",
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp).semantics { heading() },
            color = TextMuted,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        OwnStatus.entries.forEach { status ->
            val chosen = current == status
            val dnd = status == OwnStatus.DoNotDisturb
            // Pausing notifications follows the statuses, set apart.
            if (dnd) HorizontalDivider(color = Border)
            DropdownMenuItem(
                text = {
                    MenuLabel(status.label, when (status) {
                        OwnStatus.DoNotDisturb -> if (chosen) dndLabel else "Pause notifications"
                        OwnStatus.Invisible -> "Appear offline"
                        OwnStatus.Online, OwnStatus.Idle -> null
                    }, 13.sp)
                },
                onClick = {
                    when (status) {
                        OwnStatus.Online -> choose(PRESENCE_ONLINE, null)
                        OwnStatus.Idle -> choose(PRESENCE_IDLE, null)
                        OwnStatus.DoNotDisturb -> dndOpen = !dndOpen
                        OwnStatus.Invisible -> choose(PRESENCE_INVISIBLE, null)
                    }
                },
                modifier = Modifier.semantics {
                    selected = chosen
                    if (dnd) stateDescription = if (dndOpen) "Expanded" else "Collapsed"
                },
                enabled = enabled,
                leadingIcon = { StatusMark(status) },
                trailingIcon = if (chosen || dnd) {
                    {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            if (chosen) MenuItemIcon(R.drawable.lucide_check, Text)
                            if (dnd) Icon(painterResource(R.drawable.lucide_chevron_right), null,
                                Modifier.padding(start = 4.dp).size(18.dp).graphicsLayer { rotationZ = if (dndOpen) 90f else 0f })
                        }
                    }
                } else null,
            )
            // The durations sit under Do Not Disturb, lined up with its label.
            if (dnd && dndOpen) DndPreset.entries.forEach { preset ->
                DropdownMenuItem(
                    text = { Text(preset.label, fontSize = 13.sp) },
                    onClick = { choose(PRESENCE_ONLINE, preset.pausedUntil(Instant.now())) },
                    enabled = enabled,
                    contentPadding = PaddingValues(start = 48.dp, end = 12.dp),
                )
            }
        }
        NotificationSaveError(state.notificationErrors[STATUS_KEY], Modifier.padding(start = 12.dp)) { viewModel.dismissNotificationError(STATUS_KEY) }
        HorizontalDivider(color = Border)
        DropdownMenuItem(
            text = { Text("Edit profile…", fontSize = 13.sp) },
            onClick = { close(); onEditProfile() },
            leadingIcon = { MenuItemIcon(R.drawable.lucide_pencil) },
        )
    }
}

