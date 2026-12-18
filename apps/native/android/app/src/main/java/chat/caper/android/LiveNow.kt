package chat.caper.android

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import chat.caper.android.model.Account
import chat.caper.android.model.AppUiState
import chat.caper.android.model.Channel
import chat.caper.android.model.Participant
import chat.caper.android.model.SpaceDetail
import chat.caper.android.model.ownPicture
import chat.caper.android.model.voiceJoinUnavailableLabel
import chat.caper.android.model.voiceRootKey
import chat.caper.android.model.Permission
import chat.caper.android.model.channelAllowsIn
import chat.caper.android.ui.*
import chat.caper.android.voice.CallRing
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceState
import chat.caper.android.voice.isSharing
import chat.caper.android.voice.sharers
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import java.util.Locale
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

// Voice in the sidebar: a live channel becomes one card in its place in the list ([ChannelVoiceCard]):
// its name and the room's timer, then faces, names and Join or Switch. Your own call's card opens
// everyone's volume. Your call's leave and share live in the account box ([AttachedVoiceDrawer]),
// visited feedback rooms sit above Channels ([LiveNowSection]), and on phones a strip under the chat
// header shows your call. Joining never changes the chat being read; the conversation header carries
// no voice, and nothing says who is speaking except the green rings on faces.

/** Ambient Deck ceramic surface, top wash, border, and recessed control tray. */
internal val LiveCallSurface = Color(0xFF121615)
internal val LiveCallBorder = Color(0xFF4CC970).copy(alpha = 0.28f)
internal val LiveCallTopWash = Color(0xFF4CC970).copy(alpha = 0.14f)
internal val LiveCallAmberBorder = Color(0xFFD8A64F).copy(alpha = 0.30f)
internal val LiveCallAmberWash = Color(0xFFD8A64F).copy(alpha = 0.13f)
internal val LiveCallTray = Color.Black.copy(alpha = 0.28f)
internal val LiveCallTrayBorder = Color.White.copy(alpha = 0.055f)
internal val LiveCallControlFill = Color.White.copy(alpha = 0.065f)
internal val LiveCallControlBorder = Color.White.copy(alpha = 0.075f)
/** Another live room's card. */
internal val LiveRoomSurface = Color(0xFF131618)
internal val LiveRoomBorder = Color.White.copy(alpha = 0.09f)
/** The phone strip under the chat header. */
internal val VoiceStripSurface = Color(0xFF1A2622)
internal val VoiceStripBorder = Color(0xFF26352F)
/** Connecting and reconnecting (#D8A64F). */
internal val VoiceAmber = Color(0xFFD8A64F)
/** A quiet row's dim headphones join. */
internal val QuietJoin = Color(0xFF687174)
/** Leave's destructive tint (web's #FF6E7F). */
internal val LeaveRed = Color(0xFFFF6E7F)

/** Your call card shows everyone up to this many; beyond it, the first ones and a "+N" tile. */
internal const val CALL_FACES_MAX = 10
/** The phone strip shows everyone up to this many; beyond it, the first four and a "+N" chip. */
internal const val STRIP_FACES_MAX = 5

/** A call is under way (joining, connected or reconnecting), not idle or failed. */
internal fun inVoice(voice: VoiceState): Boolean = voice.phase != VoiceState.Phase.IDLE && voice.phase != VoiceState.Phase.FAILED

/** A channel with people in its voice. */
internal data class LiveRoom(val channel: Channel, val people: List<Participant>)

/** What a channel row shows for voice: nothing more (quiet), another live room's card, or your call's card. */
internal enum class RowVoice { QUIET, ROOM, CALL }

/**
 * Your call's channel when it is a row of [detail]'s list (a joined channel of that space), whose row
 * then grows into your call card; otherwise null, and the card sits above the channels.
 */
internal fun callRowChannelId(detail: SpaceDetail?, voice: VoiceState): String? {
    val channelId = voice.channelId?.takeIf { inVoice(voice) } ?: return null
    if (detail == null || voice.spaceId != null && voice.spaceId != detail.space.id) return null
    return channelId.takeIf { id -> detail.channels.any { it.id == id && it.joined } }
}

/** A row's voice: your call's ([callRowId]), a joined channel with people in its voice, or quiet. */
internal fun rowVoice(channel: Channel, demo: Boolean, rosters: Map<String, List<Participant>>, callRowId: String?): RowVoice = when {
    !channel.joined -> RowVoice.QUIET
    channel.id == callRowId -> RowVoice.CALL
    rosters[voiceRootKey(demo, channel.id)].orEmpty().isNotEmpty() -> RowVoice.ROOM
    else -> RowVoice.QUIET
}

/**
 * The channel rows listed, in list order: the [shown] ones (Channels expanded, joined or browsed,
 * matching the search) and every row with voice, which collapsing or searching never hides.
 */
internal fun listedChannels(channels: List<Channel>, shown: (Channel) -> Boolean, voice: (Channel) -> RowVoice): List<Channel> =
    channels.filter { voice(it) != RowVoice.QUIET || shown(it) }

/**
 * A feedback visit's live space channel, which a team member joins like a member. It has no row in
 * the list, so its room card sits above the channels. Null while it is your call ([callChannelId]),
 * while nobody is there, and for a joined channel of the open space (its row has the card).
 */
internal fun visitedLiveRoom(state: AppUiState, callChannelId: String?): LiveRoom? {
    val visit = state.visit?.takeIf { !it.direct && it.spaceId != null && it.channelId != callChannelId } ?: return null
    val channel = state.selectedChannel?.takeIf { it.id == visit.channelId && !it.direct } ?: return null
    if (state.selectedSpace?.channels?.any { it.id == channel.id && it.joined } == true) return null
    return state.voiceRosters[channel.id]?.takeIf { it.isNotEmpty() }?.let { LiveRoom(channel, it) }
}

/** A live room's one-line names: "Maya", "Maya and Alex", "Maya, Alex and Sam", "Maya, Alex and 3 more". */
internal fun liveRoomNames(names: List<String>): String = when {
    names.size > 3 -> "${names[0]}, ${names[1]} and ${names.size - 2} more"
    names.size == 3 -> "${names[0]}, ${names[1]} and ${names[2]}"
    names.size == 2 -> "${names[0]} and ${names[1]}"
    else -> names.firstOrNull().orEmpty()
}

/**
 * A live room this device is not in: "In this call on another device" when one of its seats is
 * your account's ([Participant.own]), otherwise [names]. This device's own call uses its call UI instead.
 */
internal fun liveRoomLabel(people: List<Participant>, names: () -> String): String =
    if (people.any { it.own }) "In this call on another device" else names()

/** Your call's faces: you first, then everyone else in join order. Speaking never reorders them. */
internal fun callFaceOrder(people: List<Participant>, selfId: String?): List<Participant> {
    val self = people.firstOrNull { it.id == selfId } ?: return people
    return listOf(self) + people.filter { it.id != selfId }
}

/** Other participants in your call (excluding yourself so the attached drawer never duplicates your user row). */
internal fun otherCallParticipants(people: List<Participant>, selfId: String?): List<Participant> =
    people.filter { it.id != selfId }

/**
 * Space subtitle for [AttachedVoiceDrawer]: shown ONLY when viewing a different space
 * (`voice.spaceId != currentSpaceId`), hidden when already viewing that space or in a DM call.
 */
internal fun voiceDrawerOtherSpaceName(voice: VoiceState, currentSpaceId: String?): String? =
    voice.spaceName?.takeIf { !voice.direct && voice.spaceId != null && voice.spaceId != currentSpaceId }

/**
 * The summary on a [ChannelVoiceCard]:
 * - Own call alone: "Just you"
 * - Own call with others: "You" first, then others via [liveRoomNames]
 * - Other live rooms: [liveRoomLabel]
 */
internal fun channelVoiceSubRowLabel(people: List<Participant>, isOwnCall: Boolean, selfId: String?): String {
    if (isOwnCall) {
        val ordered = callFaceOrder(people, selfId)
        if (ordered.size <= 1) return "Just you"
        return liveRoomNames(ordered.map { if (it.id == selfId) "You" else it.name })
    }
    return liveRoomLabel(people) { liveRoomNames(people.map { it.name }) }
}

/**
 * How many faces your call card shows for [total] people when two rows hold [capacity]: everyone
 * up to ten, otherwise one fewer than fits so a "+N" tile holds the rest (the first nine and
 * "+N" at the usual widths).
 */
internal fun callFacesShown(total: Int, capacity: Int): Int {
    val slots = capacity.coerceIn(1, CALL_FACES_MAX)
    return if (total <= slots) total else slots - 1
}

/**
 * How many of your call card's faces (same people, same order) the phone strip shows for [total]
 * people: everyone up to five, so the strip and the card agree, otherwise four and a "+N" chip.
 */
internal fun stripFacesShown(total: Int): Int = if (total <= STRIP_FACES_MAX) total else STRIP_FACES_MAX - 1

/** "1 person", "12 people". */
internal fun peopleCount(count: Int): String = "$count ${if (count == 1) "person" else "people"}"

/** The full list's title: "In #design · 12 people", or for a DM's call "Call with Maya · 2 people". */
internal fun voiceListTitle(channelName: String, count: Int, direct: Boolean = false): String =
    "${if (direct) "Call with " else "In #"}$channelName · ${peopleCount(count)}"

/** Connection progress, or a lost microphone; the joined call's participant count belongs with its faces. */
internal fun callStatusLabel(voice: VoiceState): String? = when (voice.phase) {
    VoiceState.Phase.CONNECTING -> "Connecting…"
    VoiceState.Phase.RECONNECTING -> "Reconnecting…"
    VoiceState.Phase.CONNECTED -> if (voice.microphoneLost) "Microphone disconnected" else voice.ring?.label
    else -> null
}

/** What the full list says about someone, the most telling first. */
internal enum class VoiceListStatus { Speaking, LocallyMuted, Deafened, Muted }

internal fun voiceListStatus(self: Boolean, speaking: Boolean, locallyMuted: Boolean, deafened: Boolean, muted: Boolean): VoiceListStatus? = when {
    speaking -> VoiceListStatus.Speaking
    locallyMuted && !self -> VoiceListStatus.LocallyMuted
    deafened -> VoiceListStatus.Deafened
    muted -> VoiceListStatus.Muted
    else -> null
}

internal fun voiceListStatusLabel(status: VoiceListStatus, name: String): String = when (status) {
    VoiceListStatus.Speaking -> "Speaking"
    VoiceListStatus.LocallyMuted -> "You muted $name"
    VoiceListStatus.Deafened -> "Deafened"
    VoiceListStatus.Muted -> "Muted"
}

/** A channel's one-tap voice action: Join, Switch (you are in a call elsewhere) or Joining…, and whether it can be pressed now. */
internal data class VoiceJoinAction(
    val switch: Boolean,
    /** A join to this channel is waiting for permission or connecting. */
    val joining: Boolean,
    val enabled: Boolean,
    /** Why Join can't be pressed yet (web's tooltip), or null. */
    val unavailableLabel: String?,
    /** A DM's call, named by the DM ([description]'s name is the peer's or the group's) rather than a channel. */
    val direct: Boolean = false,
) {
    fun description(channelName: String): String = when {
        direct && joining -> "Joining the call with $channelName"
        direct && switch -> "Switch to the call with $channelName"
        direct -> "Join the call with $channelName"
        joining -> "Joining voice in #$channelName"
        switch -> "Switch voice to #$channelName"
        else -> "Join voice in #$channelName"
    }

    /** The accessible name, which says why Join is unavailable while it is. */
    fun label(channelName: String): String = if (joining || enabled) description(channelName) else unavailableLabel ?: description(channelName)
}

/** The same rules as before the redesign: one join at a time, never mid-connection, and only where voice is available. */
internal fun voiceJoinAction(state: AppUiState, voice: VoiceState, pending: VoiceJoinIntent?, channel: Channel): VoiceJoinAction {
    val active = voice.channelId.takeIf { inVoice(voice) }
    val available = state.voiceAvailable(channel)
    val denied = channel.id in state.deniedVoiceChannels
    // Connect, from the channel's bits; DMs and channels whose bits aren't known here are the server's to refuse.
    val connect = channel.direct || state.channelAllowsIn(channel.spaceId, channel.id, Permission.CONNECT) != false
    val joining = (active == channel.id && voice.phase == VoiceState.Phase.CONNECTING) || pending?.channelId == channel.id
    val ready = pending == null && voice.phase != VoiceState.Phase.CONNECTING && voice.phase != VoiceState.Phase.RECONNECTING &&
        !denied && available == true && connect
    return VoiceJoinAction(
        switch = active != null && active != channel.id, joining = joining, enabled = ready && !joining,
        unavailableLabel = when { denied -> null; !connect -> "You don’t have permission to join voice in this channel."; else -> voiceJoinUnavailableLabel(available) },
        direct = channel.direct,
    )
}

/** Your call's clock: the channel's shared one while you are still connecting, then the call's own. */
internal fun callSessionStartedAt(state: AppUiState, voice: VoiceState): Long? {
    val channelId = voice.channelId ?: return voice.sessionStartedAt
    val demo = state.selectedSpace?.space?.let { it.demo && it.id == voice.spaceId } == true
    return if (voice.phase == VoiceState.Phase.CONNECTING) state.voiceSessionStartedAt[voiceRootKey(demo, channelId)] ?: voice.sessionStartedAt
    else voice.sessionStartedAt
}

/** A call participant's name, yours from your saved profile at once. */
private fun callName(person: Participant, voice: VoiceState, account: Account?): String =
    if (person.id == voice.selfId) account?.displayName ?: person.name else person.name

/** Your own face follows your saved picture at once; others' come with the roster. */
private fun callPicture(person: Participant, voice: VoiceState, account: Account?): Pair<String?, String?> =
    if (person.id == voice.selfId && account != null) ownPicture(account, person.avatarAsset, person.avatarUrl)
    else person.avatarAsset to person.avatarUrl

/** Your own mascot follows your saved profile at once too; others' come with the roster. */
private fun callAvatarId(person: Participant, voice: VoiceState, account: Account?): Int? =
    if (person.id == voice.selfId && account != null) account.avatarId else person.avatarId

internal fun formatVoiceSessionDuration(startedAt: Long, now: Long): String {
    val seconds = ((now - startedAt).coerceAtLeast(0L) / 1_000L)
    val hours = seconds / 3_600
    val minutes = (seconds % 3_600) / 60
    val remainder = seconds % 60
    return if (hours == 0L) "%02d:%02d".format(Locale.ROOT, minutes, remainder)
    else "%d:%02d:%02d".format(Locale.ROOT, hours, minutes, remainder)
}

@Composable internal fun VoiceSessionTimer(startedAt: Long, modifier: Modifier = Modifier, color: Color = VoiceSessionGreen) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val covered = LocalSpaceGlowPaused.current
    var now by remember(startedAt) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(startedAt, covered, lifecycle) {
        if (covered) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                now = System.currentTimeMillis()
                delay(1_000L - now.mod(1_000L))
            }
        }
    }
    val duration = formatVoiceSessionDuration(startedAt, now)
    Text(
        duration,
        modifier.clearAndSetSemantics {
            contentDescription = "Call duration"
            stateDescription = duration
        },
        color = color,
        fontSize = 11.sp,
        maxLines = 1,
        // Inrond's tabular figures, as on web, so nothing shifts each second.
        style = TabularNumbers,
    )
}

/** Web prepares the join on touch-down, before the tap completes. */
@Composable internal fun Modifier.prepareVoiceOnPress(active: Boolean, prepare: () -> Unit): Modifier {
    val latest by rememberUpdatedState(prepare)
    return pointerInput(active) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            if (active) latest()
        }
    }
}

/** A quiet channel row's one-tap join: dim headphones in a 44dp target, always shown on touch. */
@Composable internal fun RowVoiceJoin(channelName: String, action: VoiceJoinAction, join: () -> Unit, prepare: () -> Unit) {
    val interactions = remember { MutableInteractionSource() }
    IconButton(join, Modifier.size(44.dp).prepareVoiceOnPress(action.enabled, prepare).semantics {
        contentDescription = action.label(channelName)
        if (action.joining) stateDescription = "Busy"
    }, enabled = action.enabled, interactionSource = interactions) {
        Icon(painterResource(R.drawable.lucide_headphones), null, Modifier.size(18.dp).iconMotion(IconMotion.Headphones, interactions),
            tint = when { action.joining -> VoiceSessionGreen; action.enabled -> QuietJoin; else -> QuietJoin.copy(alpha = 0.5f) })
    }
}

/** A disabled control still keeps its taps from the card or strip around it, which would otherwise act on them. */
private fun Modifier.keepsTaps(): Modifier = pointerInput(Unit) { detectTapGestures {} }

/** A live room's Join (eggshell) or Switch (neutral) button; Joining… and unavailable step back to neutral chrome. */
@Composable internal fun VoiceJoinButton(channelName: String, action: VoiceJoinAction, join: () -> Unit, prepare: () -> Unit, modifier: Modifier = Modifier) {
    val label = when { action.joining -> "Joining…"; action.switch -> "Switch"; else -> "Join" }
    val colors = if (action.switch) ButtonDefaults.buttonColors(
        containerColor = SurfaceRaised, contentColor = Text, disabledContainerColor = SurfaceRaised, disabledContentColor = TextMuted,
    ) else primaryButtonColors()
    Button(
        join,
        modifier.keepsTaps().heightIn(min = 40.dp).prepareVoiceOnPress(action.enabled, prepare).semantics {
            contentDescription = action.label(channelName)
            if (action.joining) stateDescription = "Busy"
        },
        enabled = action.enabled,
        shape = MaterialTheme.shapes.small,
        colors = colors,
        border = if (action.switch) BorderStroke(1.dp, Border) else null,
        contentPadding = PaddingValues(horizontal = 14.dp),
    ) { Text(label, fontSize = 12.sp, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false) }
}

/** Compact Join/Switch pill on another room's [ChannelVoiceCard]. */
@Composable private fun VoiceJoinPill(channelName: String, action: VoiceJoinAction, join: () -> Unit, prepare: () -> Unit, modifier: Modifier = Modifier) {
    val label = when { action.joining -> "Joining…"; action.switch -> "Switch"; else -> "Join" }
    val colors = if (action.switch) ButtonDefaults.buttonColors(
        containerColor = SurfaceRaised, contentColor = Text, disabledContainerColor = SurfaceRaised, disabledContentColor = TextMuted,
    ) else primaryButtonColors()
    Button(
        join,
        modifier.keepsTaps().heightIn(min = 30.dp).prepareVoiceOnPress(action.enabled, prepare).semantics {
            contentDescription = action.label(channelName)
            if (action.joining) stateDescription = "Busy"
        },
        enabled = action.enabled,
        shape = PillShape,
        colors = colors,
        border = if (action.switch) BorderStroke(1.dp, Border) else null,
        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
    ) { Text(label, fontSize = 11.sp, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false) }
}

/**
 * Visited feedback channel's live room above Channels when it has no row in the open space's list.
 * Your active call always lives in [AttachedVoiceDrawer] inside [AccountBar], never here.
 */
@Composable internal fun LiveNowSection(
    state: AppUiState,
    voice: VoiceState,
    pendingVoiceJoin: VoiceJoinIntent?,
    joinVoice: (Channel) -> Unit,
    prepareVoice: (Channel) -> Unit,
    openChannel: (Channel) -> Unit,
    modifier: Modifier = Modifier,
) {
    val detail = state.selectedSpace
    val room = if (BuildConfig.ENABLE_NATIVE_VOICE) visitedLiveRoom(state, voice.channelId.takeIf { inVoice(voice) }) else null
    if (room == null) return
    Column(modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        key(room.channel.id) {
            LiveRoomCard(
                room, voiceJoinAction(state, voice, pendingVoiceJoin, room.channel),
                state.voiceSessionStartedAt[voiceRootKey(detail?.space?.let { it.demo && it.id == room.channel.spaceId } == true, room.channel.id)],
                open = { openChannel(room.channel) }, join = { joinVoice(room.channel) }, prepare = { prepareVoice(room.channel) },
            )
        }
    }
}

/** Above the channels, a visited channel's live room: its name and timer, then who is there and Join or Switch. A tap anywhere but Join opens its chat. */
@Composable internal fun LiveRoomCard(
    room: LiveRoom,
    action: VoiceJoinAction,
    sessionStartedAt: Long?,
    open: () -> Unit,
    join: () -> Unit,
    prepare: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val channel = room.channel
    Column(
        modifier.entrance(MOTION_BASE, dy = 4.dp).fillMaxWidth().clip(CardShape)
            .background(LiveRoomSurface).border(1.dp, LiveRoomBorder, CardShape)
            .clickable(onClickLabel = "Open chat", role = Role.Button, onClick = open).padding(bottom = 8.dp),
    ) {
        Row(Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 2.dp).heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(painterResource(if (channel.private) R.drawable.lucide_lock_keyhole else R.drawable.lucide_hash), null, Modifier.size(15.dp), tint = TextMuted)
            Spacer(Modifier.width(4.dp))
            Text(channel.name, Modifier.weight(1f), color = Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            sessionStartedAt?.let { VoiceSessionTimer(it, Modifier.padding(start = 8.dp), color = TextMuted) }
        }
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(Modifier.clearAndSetSemantics {}, verticalAlignment = Alignment.CenterVertically) {
                VoiceFaces(room.people, 3, 22.dp, LiveRoomSurface)
                if (room.people.size > 3) Box(
                    Modifier.padding(start = 4.dp).height(22.dp).clip(PillShape).background(LiveRoomBorder).padding(horizontal = 6.dp),
                    contentAlignment = Alignment.Center,
                ) { Text("+${room.people.size - 3}", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1, style = TabularNumbers) }
            }
            Spacer(Modifier.width(6.dp))
            Text(liveRoomLabel(room.people) { liveRoomNames(room.people.map { it.name }) }, Modifier.weight(1f), color = TextMuted, fontSize = 12.sp,
                maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.width(8.dp))
            VoiceJoinButton(room.channel.name, action, join, prepare)
        }
    }
}

private val SubRowFaceSize = 20.dp

/**
 * A live channel's card, in its place in the list. Its title row is the channel (a tap opens the
 * chat) with the room's timer at the end: green on your call's card, muted on others', and the
 * connecting signal while you join. Under it, the faces and names, and Join or Switch on others'.
 * Your call's card wears an emerald wash (amber while connecting or reconnecting); a tap on its
 * faces or names lists everyone in it ([CallPeopleList]), a tap on a face opens that person's
 * volume, and a long press opens [VoiceCallListSheet].
 * [titleModifier], [titleMarks] and [titleActions] carry the channel row's selection, unread and
 * mute marks, and its options menu.
 */
@Composable internal fun ChannelVoiceCard(
    channelName: String,
    people: List<Participant>,
    isOwnCall: Boolean,
    sessionStartedAt: Long?,
    voice: VoiceState?,
    account: Account?,
    joinAction: VoiceJoinAction?,
    open: () -> Unit,
    join: () -> Unit,
    prepare: () -> Unit,
    modifier: Modifier = Modifier,
    isPrivate: Boolean = false,
    selected: Boolean = false,
    titleModifier: Modifier = Modifier,
    titleMarks: @Composable RowScope.() -> Unit = {},
    titleActions: @Composable RowScope.() -> Unit = {},
) {
    val ordered = if (isOwnCall) callFaceOrder(people, voice?.selfId) else people
    val joining = isOwnCall && voice?.phase == VoiceState.Phase.CONNECTING
    val reconnecting = isOwnCall && voice?.phase == VoiceState.Phase.RECONNECTING
    val pending = joining || reconnecting
    val wash = when {
        pending -> VoiceAmber.copy(alpha = 0.06f)
        isOwnCall -> VoiceSessionGreen.copy(alpha = 0.06f)
        else -> Color.White.copy(alpha = 0.03f)
    }
    val edge = when {
        pending -> VoiceAmber.copy(alpha = 0.34f)
        isOwnCall -> VoiceSessionGreen.copy(alpha = 0.34f)
        else -> BorderSubtle
    }
    val label = channelVoiceSubRowLabel(ordered, isOwnCall, voice?.selfId)
    // Your call's card opens everyone's volume; while you join, a tap opens the chat like others' cards.
    val volumeControls = isOwnCall && voice != null && !joining
    var expanded by remember { mutableStateOf(false) }
    var openId by remember { mutableStateOf<String?>(null) }
    var sheetOpen by remember { mutableStateOf(false) }
    LaunchedEffect(volumeControls, voice?.phase) {
        if (!volumeControls || voice == null || !inVoice(voice)) { expanded = false; openId = null; sheetOpen = false }
    }
    val shape = ControlShape
    Column(
        modifier.entrance(MOTION_BASE, dy = 4.dp)
            .fillMaxWidth()
            .padding(vertical = 2.dp)
            .clip(shape)
            .background(wash)
            .border(1.dp, edge, shape)
            .padding(start = 4.dp, end = 2.dp, bottom = 4.dp),
    ) {
        Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(
                titleModifier.weight(1f).fillMaxHeight()
                    .clickable(role = Role.Button, onClickLabel = "Open chat", onClick = open)
                    .padding(start = 4.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    painterResource(if (isPrivate) R.drawable.lucide_lock_keyhole else R.drawable.lucide_hash), null, Modifier.size(15.dp),
                    tint = when {
                        isOwnCall && !pending -> VoiceSessionGreen
                        selected -> TerracottaBright
                        else -> TextMuted
                    },
                )
                Spacer(Modifier.width(6.dp))
                Text(channelName, Modifier.weight(1f), color = Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                titleMarks()
                when {
                    joining -> ConnectingSignal(Modifier.padding(start = 6.dp, end = 2.dp))
                    sessionStartedAt != null -> VoiceSessionTimer(
                        sessionStartedAt, Modifier.padding(start = 6.dp),
                        color = if (isOwnCall && !reconnecting) VoiceSessionGreen else TextMuted,
                    )
                }
            }
            titleActions()
        }
        if (expanded && voice != null) {
            CallPeopleList(voice, account, openId, toggle = { id -> openId = if (openId == id) null else id }) {
                expanded = false; openId = null
            }
        } else Row(
            Modifier.fillMaxWidth().heightIn(min = 36.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                Modifier.weight(1f).heightIn(min = 36.dp).clip(ItemShape)
                    .then(
                        if (volumeControls) Modifier.combinedClickable(
                            onClickLabel = "Show everyone", role = Role.Button,
                            onLongClickLabel = "Open volume controls", onLongClick = { sheetOpen = true },
                            onClick = { expanded = true },
                        ) else Modifier.clickable(onClickLabel = "Open chat", role = Role.Button, onClick = open),
                    )
                    .semantics {
                        contentDescription = "Voice in #$channelName, ${peopleCount(ordered.size)}"
                        if (volumeControls) stateDescription = "Collapsed"
                    }
                    .padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (ordered.isNotEmpty()) {
                    val openPerson: (String) -> Unit = { id -> openId = id; expanded = true }
                    SubRowFaces(ordered, isOwnCall = isOwnCall, voice = voice, account = account, ring = SurfaceSidebar,
                        openPerson = openPerson.takeIf { volumeControls })
                }
                val status = if (isOwnCall && ordered.size <= 1) voice?.let(::callStatusLabel) else null
                Text(
                    status ?: label,
                    Modifier.weight(1f),
                    color = when {
                        status == CallRing.NO_ANSWER.label -> TextMuted
                        status == CallRing.CALLING.label -> VoiceSessionGreen
                        pending || status != null -> VoiceAmber
                        isOwnCall -> VoiceSessionGreen
                        else -> TextMuted
                    },
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!isOwnCall && joinAction != null) {
                VoiceJoinPill(channelName, joinAction, join, prepare, Modifier.padding(end = 4.dp))
            }
        }
    }
    if (sheetOpen && voice != null) {
        VoiceCallListSheet(voice, account, openId = if (ordered.size <= 1) voice.selfId else otherCallParticipants(voice.participants, voice.selfId).singleOrNull()?.id) {
            sheetOpen = false
        }
    }
}

/** Web's live signal: three amber bars rising in turn while your call connects; still under reduced motion. */
@Composable private fun ConnectingSignal(modifier: Modifier = Modifier) {
    val still = reducedMotion()
    val wave = if (still) null else rememberInfiniteTransition(label = "connecting").animateFloat(
        0f, 1f, infiniteRepeatable(tween(900, easing = LinearEasing)), label = "connecting wave",
    )
    Row(
        modifier.height(12.dp).clearAndSetSemantics { contentDescription = "Connecting" },
        verticalAlignment = Alignment.Bottom,
        horizontalArrangement = Arrangement.spacedBy(2.5.dp),
    ) {
        listOf(8.dp, 12.dp, 10.dp).forEachIndexed { index, barHeight ->
            Box(
                Modifier.width(2.5.dp).height(barHeight)
                    .graphicsLayer {
                        val phase = wave?.value?.let { ((it - index * 0.2f) % 1f + 1f) % 1f }
                        // Up and back down once a cycle, from 35% height and 45% opacity.
                        val lift = phase?.let { 0.5f - 0.5f * kotlin.math.cos(it * 2f * Math.PI.toFloat()) } ?: 1f
                        transformOrigin = TransformOrigin(0.5f, 1f)
                        scaleY = 0.35f + 0.65f * lift
                        alpha = 0.45f + 0.55f * lift
                    }
                    .background(VoiceAmber, PillShape),
            )
        }
    }
}

/**
 * Everyone in your call, inline in its card: face (speaking ring), name ("You" for yourself), and
 * small screen and red microphone marks. A tap on a connected call's row opens that person's volume
 * under it, one person at a time: your Input and Output, or someone's Volume and Mute for me.
 */
@Composable private fun CallPeopleList(voice: VoiceState, account: Account?, openId: String?, toggle: (String) -> Unit, hide: () -> Unit) {
    val people = callFaceOrder(voice.participants, voice.selfId)
    val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
    val controls = voice.phase == VoiceState.Phase.CONNECTED
    Column(Modifier.fillMaxWidth().padding(end = 2.dp), verticalArrangement = Arrangement.spacedBy(1.dp)) {
        people.forEach { person ->
            key(person.id) {
                val self = person.id == voice.selfId
                val name = callName(person, voice, account)
                val (asset, url) = callPicture(person, voice, account)
                val speaking = person.id in liveSpeaking || person.id in voice.speakingParticipants
                val sharing = voice.isSharing(person)
                val muted = if (self) voice.muted || voice.deafened else person.muted || person.deafened
                val open = controls && openId == person.id
                Column(Modifier.fillMaxWidth()) {
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 40.dp).clip(ItemShape)
                            .background(if (open) Text.copy(alpha = 0.05f) else Color.Transparent)
                            .then(if (controls) Modifier.clickable(role = Role.Button, onClickLabel = if (open) "Hide volume" else "Show volume") { toggle(person.id) }
                                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" } else Modifier)
                            .padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Avatar(name, 22.dp, Modifier.clearAndSetSemantics {}, avatarId = callAvatarId(person, voice, account), speaking = speaking,
                            avatarAsset = asset, avatarUrl = url, voiceRing = true)
                        Text(if (self) "You" else name, Modifier.weight(1f), color = MessageText, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (sharing) Icon(painterResource(R.drawable.lucide_screen_share), "Sharing their screen", Modifier.size(13.dp), tint = TextMuted)
                        if (muted) Icon(painterResource(R.drawable.lucide_mic_off), "Muted", Modifier.size(13.dp), tint = VoiceOff)
                    }
                    if (open) Column(Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 4.dp, bottom = 6.dp)) {
                        PersonAudioControls(voice, person, hint = false)
                    }
                }
            }
        }
        TextButton(hide, Modifier.heightIn(min = 36.dp), shape = ItemShape, colors = neutralTextButtonColors(TextMuted),
            contentPadding = PaddingValues(horizontal = 6.dp)) { Text("Hide", fontSize = 12.sp) }
    }
}

/**
 * One person's volume in your call, which only changes what you hear: your own Input and Output
 * ([OwnVolumeSliders]), or someone's Volume and Mute for me.
 */
@Composable private fun PersonAudioControls(voice: VoiceState, person: Participant, hint: Boolean) {
    val context = LocalContext.current
    if (person.id == voice.selfId) OwnVolumeSliders(voice)
    else Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val volume = voice.participantVolumes[person.id] ?: 100
        VolumeFillBar("Volume", volume, { VoiceCallService.setParticipantVolume(context, person.id, it) },
            accessibilityLabel = "${person.name} volume")
        // SurfaceRaised also names surfaceVariant, so the sheet inherits TextMuted: keep the label primary.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("Mute for me", Modifier.weight(1f), fontSize = 12.sp, color = Text)
            Switch(person.id in voice.locallyMutedParticipants, { VoiceCallService.toggleParticipantMute(context, person.id) },
                modifier = Modifier.semantics { contentDescription = "Mute ${person.name} for me" }, colors = caperSwitchColors())
        }
        if (hint) Text("Only changes what you hear.", color = TextMuted, fontSize = 10.sp)
    }
}

/** [openPerson], when set, makes each face open that person's audio controls (yours for your own face). */
@Composable private fun SubRowFaces(people: List<Participant>, isOwnCall: Boolean, voice: VoiceState?, account: Account?, ring: Color, openPerson: ((String) -> Unit)? = null) {
    val shown = people.take(3)
    val overflow = people.size - shown.size
    if (shown.isEmpty()) return
    val step = SubRowFaceSize - 5.dp
    Row(if (openPerson == null) Modifier.clearAndSetSemantics {} else Modifier, verticalAlignment = Alignment.CenterVertically) {
        if (isOwnCall && voice != null) {
            val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
            Box(Modifier.size(width = step * (shown.size - 1) + SubRowFaceSize, height = SubRowFaceSize)) {
                shown.forEachIndexed { index, person ->
                    key(person.id) {
                        val name = callName(person, voice, account)
                        val (asset, url) = callPicture(person, voice, account)
                        val speaking = person.id in liveSpeaking || person.id in voice.speakingParticipants
                        val faceName = if (person.id == voice.selfId) "$name (you)" else name
                        Avatar(
                            name, SubRowFaceSize,
                            Modifier.offset(x = step * index).zIndex(if (speaking) 1f else 0f).then(
                                // Unclipped, so the speaking ring drawn outside the face still shows.
                                if (openPerson != null) Modifier.clickable(
                                    interactionSource = null, indication = ripple(bounded = false, radius = SubRowFaceSize / 2 + 2.dp),
                                    onClickLabel = "Open volume controls", role = Role.Button,
                                ) { openPerson(person.id) }
                                    .semantics { contentDescription = if (voice.isSharing(person)) "$faceName, sharing their screen" else faceName }
                                else Modifier.clearAndSetSemantics {},
                            ),
                            avatarId = callAvatarId(person, voice, account), speaking = speaking, avatarAsset = asset, avatarUrl = url,
                            outline = BorderStroke(1.5.dp, ring), voiceRing = true,
                        )
                        if (voice.isSharing(person)) ScreenShareBadge(
                            Modifier.offset(x = step * index + SubRowFaceSize - 11.dp, y = (-3).dp).zIndex(2f),
                            size = 13.dp, ring = ring,
                        )
                    }
                }
            }
            if (overflow > 0) {
                val foldedSpeaking = people.drop(3).any { it.id in liveSpeaking || it.id in voice.speakingParticipants }
                Box(
                    Modifier.clearAndSetSemantics {}.padding(start = 4.dp).height(SubRowFaceSize).clip(PillShape).background(LiveRoomBorder)
                        .then(if (foldedSpeaking) Modifier.border(1.5.dp, VoiceSessionGreen, PillShape) else Modifier)
                        .padding(horizontal = 5.dp),
                    contentAlignment = Alignment.Center,
                ) { Text("+$overflow", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1, style = TabularNumbers) }
            }
        } else {
            VoiceFaces(people, 3, SubRowFaceSize, ring)
            if (overflow > 0) {
                Box(
                    Modifier.padding(start = 4.dp).height(SubRowFaceSize).clip(PillShape).background(LiveRoomBorder)
                        .padding(horizontal = 5.dp),
                    contentAlignment = Alignment.Center,
                ) { Text("+$overflow", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1, style = TabularNumbers) }
            }
        }
    }
}

/**
 * Your call's part of [AccountBar]'s card, above your profile row. When your call's channel has its
 * card in the list shown ([listed]), one slim row: a live dot and `#channel` (a tap opens the chat),
 * then Share and Leave; the card carries the timer and the people. Otherwise (another space, a DM's
 * call, a visited room) the drawer: `#channel` or the DM over dot · timer or status · space name,
 * Share and Leave, and the others' faces and names, which open everyone's volume
 * ([VoiceCallListSheet]). On phones ([narrow]) the profile row has no Mute or Deafen, so they sit
 * beside Share and Leave.
 */
@Composable internal fun AttachedVoiceDrawer(
    voice: VoiceState,
    account: Account?,
    /** Shown as a muted subtitle ONLY when viewing a different space (`voiceSpaceId != currentSpaceId`). */
    otherSpaceName: String?,
    sessionStartedAt: Long?,
    narrow: Boolean,
    open: () -> Unit,
    leave: () -> Unit,
    modifier: Modifier = Modifier,
    /** Your call's channel card is in the list shown ([callRowChannelId]). */
    listed: Boolean = false,
) {
    val joining = voice.phase == VoiceState.Phase.CONNECTING
    val reconnecting = voice.phase == VoiceState.Phase.RECONNECTING
    val pending = joining || reconnecting
    val statusText = callStatusLabel(voice)
    val quietStatus = statusText == CallRing.NO_ANSWER.label
    val dotColor = when {
        quietStatus -> TextMuted
        pending -> VoiceAmber
        else -> VoiceSessionGreen
    }
    val place = if (voice.direct) voice.channelName.orEmpty() else "#${voice.channelName.orEmpty()}"
    val others = otherCallParticipants(voice.participants, voice.selfId)
    val showTimer = !joining && sessionStartedAt != null
    var listOpen by remember { mutableStateOf(false) }
    LaunchedEffect(voice.phase, listed) { if (!inVoice(voice) || listed) listOpen = false }

    if (listed) {
        Row(
            modifier.fillMaxWidth().heightIn(min = 44.dp).padding(start = 8.dp, end = 8.dp, top = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                Modifier.weight(1f).heightIn(min = 36.dp).clip(ItemShape)
                    .clickable(onClickLabel = "Open chat", role = Role.Button, onClick = open)
                    .padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Box(Modifier.size(6.dp).clip(CircleShape).background(dotColor))
                Text(place, color = Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            DrawerCallActions(voice, narrow, leave)
        }
        return
    }

    Column(modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(
                Modifier.weight(1f)
                    .clip(MaterialTheme.shapes.small)
                    .clickable(onClickLabel = "Open chat", role = Role.Button, onClick = open)
                    .padding(vertical = 2.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    place,
                    color = Text,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    Box(Modifier.size(6.dp).clip(CircleShape).background(dotColor))
                    if (statusText != null) {
                        Text(
                            statusText,
                            color = when (statusText) {
                                CallRing.CALLING.label -> VoiceSessionGreen
                                CallRing.NO_ANSWER.label -> TextMuted
                                else -> VoiceAmber
                            },
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    } else if (!showTimer) {
                        Text("In voice", color = VoiceSessionGreen, fontSize = 11.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                    }
                    if (showTimer) {
                        if (statusText != null) Text("·", color = TextMuted, fontSize = 11.sp, maxLines = 1)
                        VoiceSessionTimer(
                            sessionStartedAt!!,
                            color = if (reconnecting) TextMuted else VoiceSessionGreen,
                        )
                    }
                    otherSpaceName?.let { space ->
                        Text("·", color = TextMuted, fontSize = 11.sp, maxLines = 1)
                        Text(
                            space,
                            Modifier.weight(1f, fill = false),
                            color = TextMuted,
                            fontSize = 11.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            DrawerCallActions(voice, narrow, leave)
        }
        if (!joining && others.isNotEmpty()) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(Border))
            val otherNames = liveRoomNames(others.map { callName(it, voice, account) })
            Row(
                Modifier.fillMaxWidth()
                    .clickable(role = Role.Button, onClickLabel = "Open volume controls") { listOpen = true }
                    .padding(horizontal = 10.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier.fillMaxWidth().clearAndSetSemantics {
                        contentDescription = "Others in $place: $otherNames. Open volume controls"
                    },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    DrawerOtherFaces(others, voice, account)
                    Text(
                        otherNames,
                        Modifier.weight(1f),
                        color = TextMuted,
                        fontSize = 12.sp,
                        maxLines = 1,
                        softWrap = false,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text("Volume", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                        Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(12.dp), tint = TextMuted)
                    }
                }
            }
        }
    }

    if (listOpen) {
        VoiceCallListSheet(voice, account, openId = null) { listOpen = false }
    }
}

/** The account box's small call buttons. */
private val DockButtonSize = 30.dp

/**
 * The account box's call buttons: on phones Mute and Deafen, then Share (when it is offered, green
 * while you share) and Leave, a red wash; while you join, Cancel.
 */
@Composable private fun DrawerCallActions(voice: VoiceState, narrow: Boolean, leave: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val joining = voice.phase == VoiceState.Phase.CONNECTING
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        if (narrow) {
            CallToggle(
                voice.muted,
                if (voice.muted) R.drawable.lucide_mic_off else R.drawable.lucide_mic,
                if (voice.muted) "Unmute microphone" else "Mute microphone",
                voice.monitoring,
                "Stop mic test to change mute",
                size = DockButtonSize,
            ) { VoiceCallService.toggleMute(context) }
            CallToggle(
                voice.deafened,
                if (voice.deafened) R.drawable.lucide_volume_x else R.drawable.lucide_headphones,
                if (voice.deafened) "Undeafen audio" else "Deafen audio",
                voice.monitoring,
                "Stop mic test to change deafen",
                size = DockButtonSize,
            ) { VoiceCallService.toggleDeafen(context) }
        }
        voice.screenShareSettings?.takeIf {
            screenSharingOffered && it.maxShares > 0 && voice.phase == VoiceState.Phase.CONNECTED && (voice.streamAllowed || voice.screenShare != null)
        }?.let { ScreenShareToggle(voice, it.maxShares, size = DockButtonSize) }
        val leaveShape = ItemShape
        LabelTooltip(if (joining) "Cancel join" else "Disconnect") {
            val interactions = remember { MutableInteractionSource() }
            if (joining) {
                Row(
                    Modifier.keepsTaps().heightIn(min = DockButtonSize).clip(leaveShape)
                        .background(Text.copy(alpha = 0.06f), leaveShape)
                        .clickable(interactionSource = interactions, indication = null, role = Role.Button, onClick = leave)
                        .semantics { contentDescription = "Disconnect" }
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Cancel", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                }
            } else {
                IconButton(
                    { Haptics.toggle(view, on = false); leave() },
                    Modifier.keepsTaps().size(DockButtonSize)
                        .background(LeaveRed.copy(alpha = 0.16f), leaveShape),
                    interactionSource = interactions,
                ) {
                    Icon(painterResource(R.drawable.lucide_phone_off), "Disconnect", Modifier.size(15.dp).iconMotion(IconMotion.Phone, interactions), tint = LeaveRed)
                }
            }
        }
    }
}

private val DrawerFaceSize = 20.dp

@Composable private fun DrawerOtherFaces(others: List<Participant>, voice: VoiceState, account: Account?) {
    val shown = others.take(4)
    val overflow = others.size - shown.size
    if (shown.isEmpty()) return
    val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
    val step = DrawerFaceSize - 5.dp
    Row(Modifier.padding(horizontal = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(width = step * (shown.size - 1) + DrawerFaceSize, height = DrawerFaceSize)) {
            shown.forEachIndexed { index, person ->
                key(person.id) {
                    val name = callName(person, voice, account)
                    val (asset, url) = callPicture(person, voice, account)
                    val speaking = person.id in liveSpeaking || person.id in voice.speakingParticipants
                    val sharing = voice.isSharing(person)
                    Avatar(
                        name, DrawerFaceSize,
                        Modifier.offset(x = step * index).zIndex(if (speaking) 1f else 0f)
                            .semantics { contentDescription = if (sharing) "$name, sharing their screen" else name },
                        avatarId = callAvatarId(person, voice, account), speaking = speaking, avatarAsset = asset, avatarUrl = url,
                        outline = BorderStroke(1.5.dp, SurfaceRaised), voiceRing = true,
                    )
                    if (sharing) ScreenShareBadge(
                        Modifier.offset(x = step * index + DrawerFaceSize - 11.dp, y = (-3).dp).zIndex(2f),
                        size = 13.dp, ring = SurfaceRaised,
                    )
                }
            }
        }
        if (overflow > 0) {
            val foldedSpeaking = others.drop(4).any { it.id in liveSpeaking || it.id in voice.speakingParticipants }
            Box(
                Modifier.padding(start = 4.dp).height(DrawerFaceSize).clip(PillShape).background(LiveRoomBorder)
                    .then(if (foldedSpeaking) Modifier.border(1.5.dp, VoiceSessionGreen, PillShape) else Modifier)
                    .padding(horizontal = 5.dp),
                contentAlignment = Alignment.Center,
            ) { Text("+$overflow", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1, style = TabularNumbers) }
        }
    }
}

/** Mute with a pressed state, in the phone strip; it matches the account bar's. */
@Composable internal fun CallMuteToggle(voice: VoiceState, onToggle: () -> Unit) {
    CallToggle(
        voice.muted, if (voice.muted) R.drawable.lucide_mic_off else R.drawable.lucide_mic,
        if (voice.muted) "Unmute microphone" else "Mute microphone", voice.monitoring, "Stop mic test to change mute", onToggle = onToggle,
    )
}

/**
 * A call toggle: pressed reads as a soft red fill. Like the account bar's, it waits while the
 * Audio test holds the microphone, and meanwhile a tap on it does nothing (not the drawer's or strip's action).
 */
@Composable internal fun CallToggle(
    pressed: Boolean,
    icon: Int,
    label: String,
    monitoring: Boolean,
    monitoringLabel: String,
    size: Dp = 44.dp,
    onToggle: () -> Unit,
) {
    val shape = if (size < 40.dp) ItemShape else ControlShape
    val view = LocalView.current
    val interactions = remember { MutableInteractionSource() }
    val iconSize = if (size < 40.dp) 15.dp else 18.dp
    LabelTooltip(label) { IconButton(
        { Haptics.toggle(view, on = !pressed); onToggle() },
        Modifier.keepsTaps().size(size)
            .background(if (pressed) LeaveRed.copy(alpha = 0.15f) else LiveCallControlFill, shape)
            .semantics { if (monitoring) stateDescription = monitoringLabel },
        enabled = !monitoring,
        interactionSource = interactions,
    ) {
        Icon(painterResource(icon), label, Modifier.size(iconSize).iconMotion(iconMotionOf(icon), interactions, toggled = pressed), tint = (if (pressed) LeaveRed else Text).copy(alpha = if (monitoring) 0.4f else 1f))
    } }
}

/**
 * Share your screen, or stop sharing it: green while you share. When the call already has its
 * [maxShares] shares it says so and does nothing.
 */
@Composable private fun ScreenShareToggle(voice: VoiceState, maxShares: Int, size: Dp = 44.dp) {
    val view = LocalView.current
    val start = rememberScreenShareStarter()
    val sharing = voice.screenShare != null
    val full = !sharing && voice.sharers().size >= maxShares
    val label = screenShareToggleLabel(sharing, full, maxShares)
    val shape = if (size < 40.dp) ItemShape else ControlShape
    val iconSize = if (size < 40.dp) 15.dp else 18.dp
    LabelTooltip(label) { IconButton(
        {
            if (full) return@IconButton
            Haptics.toggle(view, on = !sharing)
            if (sharing) VoiceCallService.stopScreenShare() else start()
        },
        Modifier.keepsTaps().size(size)
            .background(if (sharing) VoiceSessionGreen.copy(alpha = 0.14f) else Color.Transparent, shape)
            .semantics {
                contentDescription = if (sharing) "Stop sharing your screen" else "Share your screen"
                if (full) { stateDescription = label; disabled() }
            },
    ) {
        Icon(painterResource(if (sharing) R.drawable.lucide_screen_share_off else R.drawable.lucide_screen_share), null, Modifier.size(iconSize),
            tint = if (sharing) VoiceSessionGreen else Text.copy(alpha = if (full) 0.4f else 1f))
    } }
}

/** Full participant list & per-user volume controls as a bottom sheet. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun VoiceCallListSheet(voice: VoiceState, account: Account?, openId: String?, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = SurfaceRaised, contentColor = Text) {
        VoiceCallList(voice, account, openId, onDismiss,
            Modifier.fillMaxWidth().swipeCancelsPresses().verticalScroll(rememberScrollState()).padding(bottom = 24.dp))
    }
}

/**
 * Everyone in your call ("In #design · 12 people"): name, status and, while connected, others'
 * local audio (User volume 0–200% and Mute for me), which only changes what you hear, and on your
 * own row your Input and Output volume ([OwnVolumeSliders]).
 */
@Composable internal fun VoiceCallList(voice: VoiceState, account: Account?, openId: String?, close: () -> Unit, modifier: Modifier = Modifier) {
    val people = callFaceOrder(voice.participants, voice.selfId)
    val title = voiceListTitle(voice.channelName.orEmpty(), people.size, voice.direct)
    var open by remember(openId) { mutableStateOf(openId) }
    Column(modifier.semantics { paneTitle = title }) {
        Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f).semantics { heading() }, color = Text, fontSize = 15.sp, fontWeight = FontWeight.Bold,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            TextButton(close, Modifier.heightIn(min = 44.dp), shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Close") }
        }
        HorizontalDivider(color = Border)
        people.forEach { person ->
            key(person.id) { VoiceListRow(voice, person, account, open == person.id) { open = if (open == person.id) null else person.id } }
        }
    }
}

@Composable private fun VoiceListRow(voice: VoiceState, person: Participant, account: Account?, expanded: Boolean, toggle: () -> Unit) {
    val self = person.id == voice.selfId
    val name = callName(person, voice, account)
    val (asset, url) = callPicture(person, voice, account)
    val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
    val speaking = person.id in liveSpeaking || person.id in voice.speakingParticipants
    val locallyMuted = !self && person.id in voice.locallyMutedParticipants
    val status = voiceListStatus(self, speaking, locallyMuted, if (self) voice.deafened else person.deafened, if (self) voice.muted else person.muted)
    // Only a connected call has audio to adjust: someone else's as you hear it, or your own input and output.
    val controls = voice.phase == VoiceState.Phase.CONNECTED
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 18.dp, end = 8.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(name, 34.dp, avatarId = callAvatarId(person, voice, account), speaking = speaking, avatarAsset = asset, avatarUrl = url, voiceRing = true)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(if (self) "$name (you)" else name, color = if (speaking) Text else TextMuted, fontSize = 13.sp, fontWeight = if (speaking) FontWeight.Black else FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                status?.let {
                    Text(voiceListStatusLabel(it, person.name), color = when (it) {
                        VoiceListStatus.Speaking -> VoiceSessionGreen
                        VoiceListStatus.LocallyMuted -> TerracottaBright
                        else -> TextMuted
                    }, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (controls) TextButton(
                toggle,
                Modifier.heightIn(min = 44.dp).semantics {
                    contentDescription = if (self) "Your audio controls" else "Audio controls for ${person.name}"
                    stateDescription = if (expanded) "Expanded" else "Collapsed"
                },
                shape = MaterialTheme.shapes.small,
                colors = ButtonDefaults.textButtonColors(contentColor = TextMuted),
                contentPadding = PaddingValues(horizontal = 8.dp),
            ) {
                Text("Audio", fontSize = 11.sp)
                Spacer(Modifier.width(4.dp))
                DisclosureChevron(expanded, Modifier.size(14.dp))
            }
        }
        if (controls && expanded) Column(
            Modifier.fillMaxWidth().padding(start = 64.dp, end = 18.dp, bottom = 12.dp).semantics {
                contentDescription = if (self) "Your audio settings" else "${person.name} local audio settings"
            },
        ) { PersonAudioControls(voice, person, hint = true) }
    }
}

/** Phones' strip under the chat header: 56dp, its own surface and a bottom rule. */
@Composable private fun VoiceStripFrame(modifier: Modifier, onClick: (() -> Unit)?, onClickLabel: String?, content: @Composable RowScope.() -> Unit) {
    Row(
        modifier.entrance(MOTION_BASE, dy = (-4).dp).fillMaxWidth().height(56.dp).background(VoiceStripSurface)
            .drawBehind {
                val stroke = 1.dp.toPx()
                drawLine(VoiceStripBorder, Offset(0f, size.height - stroke / 2), Offset(size.width, size.height - stroke / 2), strokeWidth = stroke)
            }
            .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClickLabel = onClickLabel, onClick = onClick) else Modifier)
            .padding(start = 18.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

/**
 * Phones, in a call, under any conversation's header. It reads like the account card's call drawer
 * ([AttachedVoiceDrawer]): a live dot, the call's channel and timer over everyone's faces
 * ([VoiceStripFaces]) and names (or "Connecting…"/"Calling…"), with Mute, Deafen and End call.
 * Tapping anything but the controls opens Browse, where the call card is.
 */
@Composable internal fun VoiceCallStrip(
    voice: VoiceState, account: Account?, sessionStartedAt: Long?, openBrowse: () -> Unit, modifier: Modifier = Modifier,
    /** Mute's action; the call service's by default. */
    toggleMute: (() -> Unit)? = null,
    /** End call's action; the call service's by default. */
    leave: (() -> Unit)? = null,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val count = voice.participants.size
    val phase = when (voice.phase) {
        VoiceState.Phase.CONNECTING -> "Connecting…"
        VoiceState.Phase.RECONNECTING -> "Reconnecting…"
        else -> null
    }
    val pending = phase != null
    // Your DM call while nobody has joined: "Calling…", then "No answer".
    val ring = voice.ring?.takeIf { voice.phase == VoiceState.Phase.CONNECTED }
    // A DM's call is named by the DM (the peer or the group), a channel's by "#channel".
    val channel = if (voice.direct) voice.channelName.orEmpty() else "#${voice.channelName.orEmpty()}"
    val summary = if (voice.direct) "In a call with $channel" else "In voice in $channel"
    val people = callFaceOrder(voice.participants, voice.selfId)
    val names = liveRoomNames(people.map { if (it.id == voice.selfId) "You" else callName(it, voice, account) })
    val detail = phase ?: ring?.label ?: if (count <= 1) "Just you" else names
    val dot = if (pending) VoiceAmber else VoiceSessionGreen
    Row(
        modifier.entrance(MOTION_BASE, dy = (-4).dp).fillMaxWidth().height(60.dp)
            .background(SurfaceRaised)
            .drawBehind {
                val stroke = 1.dp.toPx()
                drawLine(Border, Offset(0f, size.height - stroke / 2), Offset(size.width, size.height - stroke / 2), strokeWidth = stroke)
            }
            .padding(start = 14.dp, end = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Column(
            Modifier.weight(1f).fillMaxHeight()
                .clickable(role = Role.Button, onClickLabel = "Show your call", onClick = openBrowse)
                .clearAndSetSemantics {
                    contentDescription = listOfNotNull(summary + if (count > 0) ", ${peopleCount(count)}" else "", phase ?: ring?.label).joinToString(". ")
                },
            verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(Modifier.size(6.dp).clip(CircleShape).background(dot))
                Text(channel, Modifier.weight(1f, fill = false), color = Text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                sessionStartedAt?.takeIf { voice.phase != VoiceState.Phase.CONNECTING }?.let {
                    VoiceSessionTimer(it, color = if (voice.phase == VoiceState.Phase.RECONNECTING) TextMuted else VoiceSessionGreen)
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (count > 0) VoiceStripFaces(voice, account)
                Text(
                    detail, color = if (pending) VoiceAmber else if (ring == CallRing.NO_ANSWER || ring == null) TextMuted else VoiceSessionGreen,
                    fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
        CallToggle(
            voice.muted, if (voice.muted) R.drawable.lucide_mic_off else R.drawable.lucide_mic,
            if (voice.muted) "Unmute microphone" else "Mute microphone", voice.monitoring, "Stop mic test to change mute", size = 42.dp,
            onToggle = toggleMute ?: { VoiceCallService.toggleMute(context) },
        )
        CallToggle(
            voice.deafened, if (voice.deafened) R.drawable.lucide_volume_x else R.drawable.lucide_headphones,
            if (voice.deafened) "Undeafen audio" else "Deafen audio", voice.monitoring, "Stop mic test to change deafen", size = 42.dp,
        ) { VoiceCallService.toggleDeafen(context) }
        // The one solid control, so it never reads as another muted toggle.
        LabelTooltip(if (voice.phase == VoiceState.Phase.CONNECTING) "Cancel join" else "End call") {
            val interactions = remember { MutableInteractionSource() }
            IconButton(
                { Haptics.toggle(view, on = false); (leave ?: { VoiceCallService.stop(context) })() },
                Modifier.keepsTaps().size(42.dp).background(LeaveRed, ControlShape),
                interactionSource = interactions,
            ) {
                Icon(painterResource(R.drawable.lucide_phone_off), "Disconnect", Modifier.size(18.dp).iconMotion(IconMotion.Phone, interactions), tint = Color.White)
            }
        }
    }
}

private val StripFaceSize = 20.dp

/**
 * The strip's faces: your call card's people in its order (you, then join order), overlapping, up
 * to five, otherwise the first four and a "+N" chip ([stripFacesShown]). A speaker's ring draws
 * above its neighbours; the chip rings when someone folded into it speaks.
 */
@Composable internal fun VoiceStripFaces(voice: VoiceState, account: Account?, modifier: Modifier = Modifier) {
    val people = callFaceOrder(voice.participants, voice.selfId)
    val shown = people.take(stripFacesShown(people.size))
    val folded = people.drop(shown.size)
    if (shown.isEmpty()) return
    val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
    val step = StripFaceSize - 6.dp
    // 4dp each side keeps room for an end face's ring.
    Row(modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(width = step * (shown.size - 1) + StripFaceSize, height = StripFaceSize)) {
            shown.forEachIndexed { index, person ->
                key(person.id) {
                    val name = callName(person, voice, account)
                    val (asset, url) = callPicture(person, voice, account)
                    val speaking = person.id in liveSpeaking || person.id in voice.speakingParticipants
                    // The strip's one summary replaces these; on their own (in tests) they name each face.
                    Avatar(name, StripFaceSize, Modifier.offset(x = step * index).zIndex(if (speaking) 1f else 0f)
                        .semantics { contentDescription = if (person.id == voice.selfId) "$name (you)" else name },
                        avatarId = callAvatarId(person, voice, account), speaking = speaking, avatarAsset = asset, avatarUrl = url,
                        outline = BorderStroke(1.5.dp, SurfaceRaised), voiceRing = true)
                }
            }
        }
        if (folded.isNotEmpty()) {
            val chip = PillShape
            Box(
                Modifier.padding(start = 4.dp).height(StripFaceSize).clip(chip).background(LiveRoomBorder)
                    .then(if (folded.any { it.id in liveSpeaking || it.id in voice.speakingParticipants }) Modifier.border(1.5.dp, VoiceSessionGreen, chip) else Modifier)
                    .padding(horizontal = 6.dp),
                contentAlignment = Alignment.Center,
            ) { Text("+${folded.size}", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1, style = TabularNumbers) }
        }
    }
}

/**
 * Phones, not in a call, reading a channel with people in its voice: how many are talking, the room's
 * timer, their faces and Join. A DM's call shows it on every layout, as "2 in call" ([label]) with Join.
 */
@Composable internal fun VoiceJoinStrip(
    channelName: String, people: List<Participant>, action: VoiceJoinAction, join: () -> Unit, prepare: () -> Unit, modifier: Modifier = Modifier,
    label: String = "${people.size} talking",
    /** The room's shared clock, shown muted beside the count. */
    sessionStartedAt: Long? = null,
) {
    VoiceStripFrame(modifier, onClick = null, onClickLabel = null) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(painterResource(if (action.direct) R.drawable.lucide_phone else R.drawable.lucide_audio_lines), null, Modifier.size(16.dp), tint = VoiceSessionGreen)
            // Measured after the faces, so the longer "In this call on another device" ends in an ellipsis instead of hiding them.
            Text(liveRoomLabel(people) { label }, Modifier.weight(1f, fill = false), color = Text, fontSize = 13.sp, fontWeight = FontWeight.Bold,
                maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, style = TabularNumbers)
            sessionStartedAt?.let { VoiceSessionTimer(it, color = TextMuted) }
            VoiceFaces(people, 3, 24.dp, VoiceStripSurface)
        }
        VoiceJoinButton(channelName, action, join, prepare)
    }
}

/**
 * A callable DM's header Call: calls (or joins the call already under way, or switches to it from
 * another call). Green while you are joining or in it, and then it does nothing more; the call's
 * controls are in the strip on phones and the call card in the sidebar.
 */
@Composable internal fun DirectCallButton(name: String, inCall: Boolean, action: VoiceJoinAction, othersInCall: Boolean, call: () -> Unit) {
    val label = when {
        inCall -> "In the call with $name"
        action.joining || action.switch || othersInCall -> action.label(name)
        action.enabled -> "Call $name"
        else -> action.unavailableLabel ?: "Call $name"
    }
    LabelTooltip(label) {
        val interactions = remember { MutableInteractionSource() }
        IconButton(
            call,
            Modifier.size(48.dp).semantics {
                contentDescription = label
                if (action.joining) stateDescription = "Busy"
            },
            enabled = !inCall && action.enabled,
            interactionSource = interactions,
        ) {
            Icon(painterResource(R.drawable.lucide_phone), null, Modifier.size(20.dp).iconMotion(IconMotion.Phone, interactions), tint = when {
                inCall || action.joining -> VoiceSessionGreen
                action.enabled -> TextMuted
                else -> TextMuted.copy(alpha = 0.5f)
            })
        }
    }
}

/**
 * A DM call ringing you while the app is open, over the top of the screen: the caller's face and
 * name, what is happening ("Maya is calling you."), Decline and Accept. It arrives like other
 * cards (still under reduced motion) and goes at once when answered or when the ring ends.
 */
@Composable internal fun IncomingCallCard(
    call: chat.caper.android.push.IncomingCall,
    avatarAsset: String?,
    avatarUrl: String?,
    accept: () -> Unit,
    decline: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = CardShape
    Surface(
        modifier.entrance(MOTION_BASE, dy = (-8).dp).fillMaxWidth().semantics {
            paneTitle = "Incoming call"
            liveRegion = LiveRegionMode.Polite
        },
        shape = shape, color = SurfaceRaised, contentColor = Text, border = BorderStroke(1.dp, LiveCallBorder), shadowElevation = 8.dp,
    ) {
        Column(Modifier.padding(start = 14.dp, end = 12.dp, top = 12.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically) {
                Avatar(call.sender, 40.dp, avatarId = call.senderAvatarId, avatarAsset = avatarAsset, avatarUrl = avatarUrl)
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(call.title, color = Text, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(painterResource(R.drawable.lucide_phone), null, Modifier.size(12.dp), tint = VoiceSessionGreen)
                        Spacer(Modifier.width(4.dp))
                        Text(call.body, color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                Button(
                    decline, Modifier.heightIn(min = 44.dp), shape = MaterialTheme.shapes.small,
                    colors = ButtonDefaults.buttonColors(containerColor = LeaveRed.copy(alpha = 0.12f), contentColor = LeaveRed),
                    contentPadding = PaddingValues(horizontal = 14.dp),
                ) {
                    Icon(painterResource(R.drawable.lucide_phone_off), null, Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Decline", fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
                Button(
                    accept, Modifier.heightIn(min = 44.dp), shape = MaterialTheme.shapes.small, colors = primaryButtonColors(),
                    contentPadding = PaddingValues(horizontal = 14.dp),
                ) {
                    Icon(painterResource(R.drawable.lucide_phone), null, Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Accept", fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}
