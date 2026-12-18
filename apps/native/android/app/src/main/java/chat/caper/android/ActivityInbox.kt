package chat.caper.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.data.ActivityFilter
import chat.caper.android.data.ActivityItem
import chat.caper.android.data.feedbackAge
import chat.caper.android.data.groupActivity
import chat.caper.android.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

private data class ActivityInboxAccountSlice(
    val own: String?,
    val directConversations: List<chat.caper.android.model.DirectConversation>,
    val blockedIds: Set<String>,
)

/** A modal inbox keeps the underlying chat draft and voice call mounted. */
@Composable internal fun ActivityInboxEntry(viewModel: CaperViewModel, modifier: Modifier = Modifier.padding(horizontal = 16.dp), onOpened: () -> Unit) {
    val inbox by viewModel.activityInbox.collectAsStateWithLifecycle()
    var shown by remember { mutableStateOf(false) }
    Row(modifier.fillMaxWidth().heightIn(min = 40.dp).clip(MaterialTheme.shapes.small)
        .clickable(role = Role.Button) { shown = true }.padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.lucide_bell), null, Modifier.size(17.dp), tint = TextMuted)
        Spacer(Modifier.width(9.dp))
        Text("Notifications", Modifier.weight(1f), color = Text, fontSize = 13.sp, maxLines = 1)
        if (inbox.unreadCount > 0) Text(if (inbox.unreadCount > 99) "99+" else "${inbox.unreadCount}",
            Modifier.clearAndSetSemantics { contentDescription = "${inbox.unreadCount} unread notifications" }, color = TerracottaBright, fontSize = 13.sp)
    }
    ActivityInboxModal(shown = shown, onDismiss = { shown = false }, viewModel = viewModel, onOpened = onOpened)
}

/** Modal Activity/Notifications inbox shared by the rail footer and onboarding screens. */
@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable internal fun ActivityInboxModal(shown: Boolean, onDismiss: () -> Unit, viewModel: CaperViewModel, onOpened: () -> Unit) {
    if (!shown) return
    val inbox by viewModel.activityInbox.collectAsStateWithLifecycle()
    val accountSlice by remember(viewModel) {
        viewModel.state.map {
            ActivityInboxAccountSlice(
                own = it.chatAuthorId ?: it.account?.id,
                directConversations = it.directConversations,
                blockedIds = it.blockedIds,
            )
        }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = remember(viewModel) {
        viewModel.state.value.let { ActivityInboxAccountSlice(it.chatAuthorId ?: it.account?.id, it.directConversations, it.blockedIds) }
    })
    val epoch = viewModel.accountEpoch
    val own = accountSlice.own
    var reacting by remember(epoch) { mutableStateOf<ActivityItem?>(null) }
    var picking by remember(epoch) { mutableStateOf(emptySet<String>()) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(viewModel) {
        viewModel.setActivityVisible(true)
        onDispose { viewModel.setActivityVisible(false) }
    }
    LaunchedEffect(lifecycle) {
        // Rows (or "all caught up") loaded ahead, or a load on its way, show at once and refresh in place.
        val loaded = viewModel.activityInbox.value
        viewModel.loadActivity(poll = loaded.loading || loaded.loaded || loaded.items.isNotEmpty())
        var first = true
        // The 15-second refresh runs only while Caper is in front: in the background
        // nothing wakes, and returning to foreground refreshes once and resumes polling.
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            if (first) first = false
            else if (!viewModel.activityInbox.value.loading) viewModel.loadActivity(poll = true)
            while (true) {
                delay(15_000)
                if (!viewModel.activityInbox.value.loading) viewModel.loadActivity(poll = true)
            }
        }
    }
    val closable = picking.isEmpty() && reacting == null
    val body: @Composable (Modifier) -> Unit = { bodyModifier ->
        Column(bodyModifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Notifications", Modifier.weight(1f), fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Text)
                TextButton(onDismiss, enabled = picking.isEmpty() && reacting == null) { Text("Done") }
            }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                ActivityFilter.entries.forEach { filter ->
                    FilterChip(inbox.filter == filter, { viewModel.filterActivity(filter, inbox.unreadOnly) },
                        label = { Text(filter.label) })
                }
            }
            Row(Modifier.toggleable(inbox.unreadOnly, role = Role.Switch) {
                viewModel.filterActivity(inbox.filter, it)
            }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.width(40.dp).height(48.dp), contentAlignment = Alignment.Center) {
                    Switch(inbox.unreadOnly, null, Modifier.wrapContentSize(unbounded = true).scale(0.75f),
                        colors = caperSwitchColors())
                }
                Text("Unread only", color = Text)
                Text("(${inbox.unreadCount})", color = TextMuted)
            }
            inbox.error?.let {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(it, Modifier.weight(1f), color = ErrorText, fontSize = 13.sp)
                    TextButton({ viewModel.loadActivity(poll = true) }, enabled = !inbox.loading) { Text("Retry") }
                }
            }
            // Background polls keep what is shown: the bar only before this view's first answer, the empty state only after it.
            // visibleItems is derived from items and expanded alone; build it and its groups once per change.
            val visible = remember(inbox.items, inbox.expanded) { inbox.visibleItems }
            val groups = remember(visible) { groupActivity(visible) }
            if (!inbox.loaded && visible.isEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (inbox.loaded && visible.isEmpty() && inbox.error == null && inbox.cursor == null) Column(
                Modifier.fillMaxWidth().padding(vertical = 20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                SquishyCaperMascot(size = 124.dp, onReportSquishes = viewModel::reportSquishes)
                Text(if (inbox.unreadOnly) "You’re all caught up" else "No notifications here yet", color = Text, fontWeight = FontWeight.Bold)
                Text(if (inbox.unreadOnly) "No unread notifications in this view." else "Messages, mentions, replies, reactions, and invitations will appear here.",
                    color = TextMuted, fontSize = 12.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            }
            // The previous filter's rows stay put until the new page replaces them: dimmed after a beat
            // (fast replies swap without a flash) and inert. Leaving the stale state is instant.
            val still = reducedMotion()
            val dim by animateFloatAsState(if (inbox.stale) 0.5f else 1f, when {
                !inbox.stale -> snap()
                still -> snap(150)
                else -> tween(MOTION_FAST, 150, EaseOut)
            }, label = "stale")
            LazyColumn(Modifier.weight(1f).graphicsLayer { alpha = dim }, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                // Neighbouring notifications from one conversation, thread or reacted message share a row.
                items(groups, key = { it.id }) { group ->
                    // Avatar, preview, location, time, Reply and React belong to the newest item.
                    val item = group.newest
                    val name = group.nameLine
                    Column(Modifier.fillMaxWidth().background(SurfaceRaised, MaterialTheme.shapes.small).padding(12.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Avatar(item.actorName, 28.dp, avatarId = item.avatarId)
                            Spacer(Modifier.width(10.dp))
                            Text("${if (group.unread) "● " else ""}$name",
                                Modifier.weight(1f).clickable(enabled = !inbox.stale && inbox.opening != group.id, role = Role.Button) {
                                    viewModel.readActivity(group, open = true) { onDismiss(); onOpened() }
                                // The dot is unread state (web: aria-label "Unread"), not a glyph to read out.
                                }.semantics { contentDescription = name; if (group.unread) stateDescription = "Unread" }, fontWeight = if (group.unread) FontWeight.Bold else FontWeight.Medium, color = Text, fontSize = 13.sp)
                            Text(feedbackAge(item.createdAt), color = TextMuted, fontSize = 11.sp)
                            if (group.unread) IconButton({ viewModel.readActivity(group) }, enabled = !inbox.stale) {
                                Icon(painterResource(R.drawable.lucide_check),
                                    if (group.items.size == 1) "Mark notification from $name read" else "Mark ${group.items.size} notifications from $name read",
                                    Modifier.size(16.dp), tint = TextMuted)
                            }
                        }
                        Column(Modifier.fillMaxWidth().clickable(enabled = !inbox.stale && inbox.opening != group.id, role = Role.Button) {
                            viewModel.readActivity(group, open = true) { onDismiss(); onOpened() }
                        }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            group.summary?.let { summary ->
                                // Custom emoji draw their pictures in the line; the text reads the same.
                                if (item.kind == "reaction" && group.reactions.any { it.second != null }) FlowRow(
                                    Modifier.clearAndSetSemantics { contentDescription = summary },
                                    verticalArrangement = Arrangement.Center, horizontalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    Text("Reacted", color = TextMuted, fontSize = 12.sp)
                                    group.reactions.forEach { (emoji, custom) -> ReactionEmoji(emoji, custom, 16.dp) }
                                    Text("to your message", color = TextMuted, fontSize = 12.sp)
                                } else Text(summary, color = TextMuted, fontSize = 12.sp)
                            }
                            Text(item.body, color = Text, fontSize = 13.sp, maxLines = 3)
                            Text(activityLocation(item), color = TextMuted, fontSize = 12.sp)
                        }
                        val direct = accountSlice.directConversations.firstOrNull { it.id == item.conversationId }
                        val writable = item.canReply && direct?.incoming != true && direct?.blocked != true && direct?.peer?.id !in accountSlice.blockedIds
                        val saving = item.id in inbox.reacting
                        if (writable) FlowRow(verticalArrangement = Arrangement.Center, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            TextButton({ viewModel.toggleActivityReply(item) }, Modifier.heightIn(min = 48.dp), enabled = !inbox.stale) { Text(if (item.id in inbox.expanded) "Close reply" else "Reply", color = TextMuted) }
                            // After you react, the message's reactions show; yours toggle off with a tap (web).
                            inbox.reactions[item.id].orEmpty().forEach { reaction ->
                                val mine = own != null && own in reaction.authorIds
                                Box(Modifier.heightIn(min = 48.dp), contentAlignment = Alignment.Center) {
                                    ReactionChip(reaction, mine, canReact = !inbox.stale && !saving,
                                        toggle = { viewModel.reactToActivity(item, reaction.emoji, !mine) }, showReactors = {})
                                }
                            }
                            TextButton({ reacting = item }, Modifier.heightIn(min = 48.dp), enabled = !inbox.stale && !saving) { Text("React", color = TextMuted) }
                        }
                        inbox.statuses[item.id]?.let {
                            Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 12.sp)
                        }
                        if (item.id in inbox.expanded) key(item.draftKey, epoch) {
                            Column(Modifier.entrance(MOTION_FAST, dy = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(item.replyLabel, color = TextMuted, fontSize = 12.sp)
                                ActivityReplyComposer(viewModel, item, writable) { picking = if (it) picking + item.id else picking - item.id }
                            }
                        }
                    }
                }
                if (inbox.cursor != null) item {
                    TextButton({ viewModel.loadActivity(more = true) }, enabled = !inbox.loading) { Text("Load more") }
                }
            }
        }
    }
    if (LocalConfiguration.current.screenWidthDp <= 760) {
        // Phones: a bottom sheet over the conversation, as web and iPhone, not a full-screen page.
        val canClose by rememberUpdatedState(closable)
        val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { it != SheetValue.Hidden || canClose })
        ModalBottomSheet({ if (canClose) onDismiss() }, sheetState = sheet, containerColor = SurfaceConversation, contentColor = Text) {
            body(Modifier.fillMaxHeight(0.76f).padding(start = 16.dp, end = 16.dp, bottom = 16.dp))
        }
    } else Dialog({ if (closable) onDismiss() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxWidth().fillMaxHeight(0.94f).padding(12.dp).widthIn(max = 620.dp),
            color = SurfaceConversation, shape = DialogShape) {
            body(Modifier.padding(16.dp))
        }
    }
    reacting?.let { item ->
        EmojiPicker({ reacting = null }, reactions = viewModel, spaceId = item.spaceId) { emoji ->
            reacting = null
            if (viewModel.accountEpoch == epoch) viewModel.reactToActivity(item, emoji)
        }
    }
}

/** Web's location line: "#channel · Space", or "Direct message". */
internal fun activityLocation(item: ActivityItem): String =
    item.spaceName?.let { space -> listOfNotNull(item.channelName?.let { "#$it" }, space).joinToString(" · ") } ?: "Direct message"

/** The profile-card composer, backed by a target-keyed draft rather than an actor DM. */
@Composable private fun ActivityReplyComposer(viewModel: CaperViewModel, item: ActivityItem, writable: Boolean, pickerInteraction: (Boolean) -> Unit) {
    val person = item.draftKey
    val draft by remember(viewModel, person) {
        viewModel.profileDrafts.state.map { it[person] ?: ProfileMessageDraft() }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = viewModel.profileDrafts.state.value[person] ?: ProfileMessageDraft())
    val capabilities by remember(viewModel) {
        viewModel.state.map { it.uploadsEnabled to (it.klipy != null) }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = remember(viewModel) { viewModel.state.value.let { it.uploadsEnabled to (it.klipy != null) } })
    val epoch = viewModel.accountEpoch
    val current = { viewModel.accountEpoch == epoch }
    DisposableEffect(person, epoch) { onDispose { pickerInteraction(false) } }
    val stage: (VoiceRecording) -> Unit = { recording ->
        if (current()) viewModel.stageProfileVoice(person, null, item.actorName, recording.file, recording.durationMs, recording.waveform)
        else recording.file.delete()
    }
    ProfileMessageComposer(item.actorName, draft, writable, capabilities.first,
        placeholder = item.replyLabel, voiceKey = person, sendLabel = "Send reply: ${item.replyLabel}",
        pickerInteraction = pickerInteraction,
        text = { if (current()) viewModel.profileDrafts.text(person, it) },
        add = { if (current()) viewModel.addProfileAttachments(person, null, item.actorName, it) },
        keyboardAttachment = { if (current()) viewModel.addProfileAttachments(person, null, item.actorName, listOf(it)).singleOrNull() else null },
        paste = { if (current()) viewModel.pasteProfileAttachments(person, null, item.actorName) },
        remove = { if (current()) viewModel.removeProfileAttachment(person, it) },
        toggleSpoiler = { if (current()) viewModel.toggleProfileAttachmentSpoiler(person, it) },
        edit = { key, change, preview -> if (current()) viewModel.editProfileAttachment(person, key, change, preview) else preview?.recycle() },
        retry = { if (current()) viewModel.retryProfileAttachment(person, it) },
        send = { if (current()) viewModel.sendActivityReply(item) },
        loadMedia = viewModel::klipyPage, mediaAvailable = capabilities.second,
        sendMedia = { gif, kind, query -> current() && viewModel.sendActivityReply(item, gif, kind, query) },
        stageVoice = stage,
        recordVoice = { recording ->
            if (current()) viewModel.sendProfileVoice(person, null, item.actorName, recording.file, recording.durationMs, recording.waveform) {}
            else recording.file.delete()
        },
        dictate = viewModel::dictate,
        listen = viewModel::liveDictation,
        retryVoice = { if (current()) viewModel.retryProfileVoice(person, null, item.actorName) {} },
        discardVoice = { if (current()) viewModel.discardProfileVoice(person) },
    )
}
