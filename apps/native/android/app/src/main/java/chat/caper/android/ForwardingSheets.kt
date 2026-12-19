package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.ApiException
import chat.caper.android.data.withFreshUrls
import chat.caper.android.data.friendlyError
import chat.caper.android.data.messageLinkRanges
import chat.caper.android.model.*
import chat.caper.android.ui.Border
import chat.caper.android.ui.EmojiImage
import chat.caper.android.ui.EmojiTextField
import chat.caper.android.ui.ErrorText
import chat.caper.android.ui.PinGold
import chat.caper.android.ui.PinGoldWash
import chat.caper.android.ui.primaryButtonColors
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.TextMuted
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.math.BigInteger
import java.util.UUID
import chat.caper.android.ui.CardShape

@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun SharedOriginal(
    message: ChatMessage, state: MessageRowState? = null, onAttachmentFailed: (ChatAttachment, Int?) -> Unit = { _, _ -> },
    forwardOwnerId: String? = null,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Avatar(message.author.name, 24.dp, avatarId = message.author.avatarId, avatarAsset = message.author.avatarAsset, avatarUrl = message.author.avatarUrl)
            Text(message.author.name, fontWeight = FontWeight.Bold, fontSize = 13.sp)
            if (message.author.admin) AdminBadge()
            if (message.editedAt != null && message.deletedAt == null) Text("edited", color = TextMuted, fontSize = 10.sp)
        }
        // A reply in the shared thread may have been deleted since: only its note stays.
        if (message.deletedAt != null) Text(DELETED_MESSAGE, color = TextMuted, fontSize = 14.sp, fontStyle = FontStyle.Italic)
        else {
            // A file-only original has empty text: show just its files, in their processing state.
            if (message.content.text.isNotEmpty()) LinkedText(message.content.text, fontSize = 14.sp, mentions = message.content.mentions)
            message.content.gif?.let { MessageGif(it) }
            MessageAttachments(
                message.content.attachments.map { it.withFreshUrls(state?.freshAttachmentUrls?.get(it.id)) }, false, onAttachmentFailed,
                state?.attachmentProgress.orEmpty(), caption = message.author.name,
                forwardOwnerId = forwardOwnerId,
            )
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                message.reactions.forEach { reaction -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    ReactionEmoji(reaction.emoji, reaction.custom, 18.dp, contentDescription = chat.caper.android.data.reactionLabel(reaction.emoji, reaction.custom))
                    Text(reaction.authorIds.size.toString(), fontSize = 12.sp)
                } }
            }
        }
    }
}

/**
 * The original's formatted text with its `http(s)://` and `www.` links (`data/Links.kt`) and, like web, its resolved
 * [mentions] as quiet, non-interactive pills.
 */
@Composable internal fun LinkedText(text: String, fontSize: TextUnit = 14.sp, mentions: List<MessageMention> = emptyList()) {
    val spans = remember(text, mentions) { highlightedMentions(text, mentions) }
    val links = remember(text, spans) { messageLinkRanges(text, spans.map { it.start until it.end }) }
    val uriHandler = LocalUriHandler.current
    var revealed by remember(text) { mutableStateOf(emptySet<Int>()) }
    val annotated = remember(text, spans, links, uriHandler, revealed) {
        messageText(text, spans, links = links, openLink = { openExternalLink(uriHandler, it) }, revealed = revealed, reveal = { revealed = revealed + it }, quiet = true)
    }
    MessageLinkText(annotated, fontSize = fontSize)
}

@Composable internal fun ForwardCard(
    message: ChatMessage, state: MessageRowState? = null, onAttachmentFailed: (ChatAttachment, Int?) -> Unit = { _, _ -> }, open: () -> Unit,
) {
    val forward = message.forward ?: return
    Surface(Modifier.padding(start = 62.dp, end = 18.dp, bottom = 8.dp).fillMaxWidth(), shape = CardShape, border = BorderStroke(1.dp, Border)) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(forward.label, color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val original = forward.message
            if (original == null) Text("Original conversation unavailable.", color = TextMuted)
            else {
                SharedOriginal(original, state, onAttachmentFailed, forwardOwnerId = message.id)
                TextButton(open, shape = MaterialTheme.shapes.small) { Text("${original.thread?.replyCount?.takeIf { it > 0 }?.let { "$it ${if (it == 1) "reply" else "replies"} · " }.orEmpty()}View conversation") }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun ForwardPickerSheet(message: ChatMessage, viewModel: CaperViewModel, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var destinations by remember { mutableStateOf<List<ForwardDestination>?>(null) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var search by remember { mutableStateOf("") }
    var note by remember { mutableStateOf(TextFieldValue()) }
    var pending by remember { mutableStateOf<List<Pair<ForwardDestination, UUID>>?>(null) }
    var confirmed by remember { mutableIntStateOf(0) }
    var sending by remember { mutableStateOf(false) }
    var scheduling by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(attempt) {
        error = null
        try { destinations = viewModel.forwardDestinations().sortedBy { "${it.spaceName} ${it.name}" } }
        catch (reason: Throwable) { if (reason is CancellationException) throw reason; error = friendlyError(reason, "Destinations are unavailable.") }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = SurfaceRaised) {
        Column(Modifier.fillMaxWidth().swipeCancelsPresses().heightIn(max = 660.dp).verticalScroll(rememberScrollState()).padding(18.dp).imePadding().semantics { paneTitle = "Forward message" }, verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Forward message", Modifier.semantics { heading() }, fontWeight = FontWeight.Bold, fontSize = 16.sp)
            Text("Shares this conversation, including future edits, reactions and replies. People in the destination can read and forward it.", color = TextMuted, fontSize = 12.sp)
            SharedOriginal(message.forward?.message ?: message)
            OutlinedTextField(search, { search = it }, label = { Text("Find a space, channel or DM") }, singleLine = true, enabled = pending == null, modifier = Modifier.fillMaxWidth())
            val terms = search.trim().split(Regex("\\s+")).map { it.removePrefix("#") }
            val visible = destinations?.filter { destination -> terms.all { "${destination.spaceName} ${destination.name}".contains(it, ignoreCase = true) } }
            visible?.forEach { destination ->
                Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).toggleable(value = destination.id in selected, enabled = pending == null, role = Role.Checkbox, onValueChange = { checked -> selected = if (checked) selected + destination.id else selected - destination.id })
                    // The search field's 16dp text inset on both sides (the checkbox draws 2dp inside its own box).
                    .padding(start = 16.dp, end = 14.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("${if (destination.direct) "" else "# "}${destination.name}", fontWeight = FontWeight.Bold)
                        Text(destination.spaceName, color = TextMuted, fontSize = 11.sp)
                    }
                    Checkbox(destination.id in selected, onCheckedChange = null, enabled = pending == null)
                }
            }
            if (destinations == null && error == null) Text("Loading destinations…", color = TextMuted)
            if (visible?.isEmpty() == true) Text("No matching destinations. Join a channel or start a DM.", color = TextMuted)
            EmojiTextField(note, { note = it }, placeholder = { Text("Add a note (optional)") }, enabled = pending == null, modifier = Modifier.fillMaxWidth(),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences))
            error?.let { Text(it, color = ErrorText); if (destinations == null) TextButton({ attempt++ }, shape = MaterialTheme.shapes.small) { Text("Retry loading") } }
            val noteFits = note.text.codePointCount(0, note.text.length) <= 4000
            // A picked time schedules the forward, with its note, to each chosen destination: one scheduled message each.
            fun schedule(at: java.time.Instant, zone: String) {
                if (sending || scheduling || selected.isEmpty()) return
                val intent = destinations.orEmpty().filter { it.id in selected }.map { it to UUID.randomUUID() }
                val text = note.text.trim()
                var scheduled = 0
                scheduling = true; error = null
                scope.launch {
                    try {
                        for ((destination, key) in intent) {
                            viewModel.scheduleForward(message, destination.id, key, text, at, zone)
                            scheduled++
                            selected = selected - destination.id
                        }
                        viewModel.confirmScheduled(at)
                        onDismiss()
                    } catch (reason: Throwable) {
                        if (reason is CancellationException) throw reason
                        val done = if (scheduled > 0) "Scheduled $scheduled ${if (scheduled == 1) "forward" else "forwards"}. Remaining forwards not scheduled. " else "Not scheduled. "
                        error = done + friendlyError(reason, "Try again.")
                    } finally { scheduling = false }
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Button({
                    if (sending || scheduling || selected.isEmpty()) return@Button
                    val intent = pending ?: destinations.orEmpty().filter { it.id in selected }.map { it to UUID.randomUUID() }
                    pending = intent
                    val text = note.text.trim()
                    sending = true; error = null
                    scope.launch {
                        try {
                            for ((destination, key) in intent) {
                                viewModel.forward(message, destination.id, key, text)
                                confirmed++
                                selected = selected - destination.id
                                pending = pending?.drop(1)
                            }
                            onDismiss()
                        }
                        catch (reason: Throwable) {
                            if (reason is CancellationException) throw reason
                            val rejected = reason is ApiException && reason.status in listOf(400, 401, 403, 404, 409, 422)
                            if (rejected) pending = null
                            // Multi-destination progress with a readable reason, never raw exception text.
                            val done = if (confirmed > 0) "Forwarded to $confirmed ${if (confirmed == 1) "destination" else "destinations"}. " else ""
                            val status = when {
                                rejected && confirmed > 0 -> "Remaining forwards not sent."
                                rejected -> "Not sent."
                                confirmed > 0 -> "The rest may not have sent. Retry to make sure they arrive."
                                else -> "May not have sent. Retry to make sure it arrives."
                            }
                            error = "$done$status ${friendlyError(reason, "Try again.")}"
                        } finally { sending = false }
                    }
                }, enabled = selected.isNotEmpty() && !sending && !scheduling && noteFits, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text(if (sending) "Forwarding…" else if (pending != null) "Retry forwards (${selected.size})" else "Forward (${selected.size})") }
                // One destination's time zones, as in the composer; several have none.
                ScheduleButton(selected.singleOrNull(), viewModel, enabled = selected.isNotEmpty() && !sending && !scheduling && pending == null && noteFits, schedule = ::schedule)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun ForwardConversationSheet(message: ChatMessage, viewModel: CaperViewModel, onDismiss: () -> Unit) {
    var conversation by remember { mutableStateOf<ForwardConversation?>(null) }
    var oldest by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var pages by remember { mutableIntStateOf(1) }
    LaunchedEffect(message.forward?.seq, attempt, pages) {
        loading = true; error = null
        try {
            var fresh = viewModel.forwardedConversation(message)
            var loadedPages = 1
            while (fresh.hasMore && fresh.messages.isNotEmpty() && (loadedPages < pages || oldest?.let { BigInteger(fresh.messages.first().seq) > BigInteger(it) } == true)) {
                val earlier = viewModel.forwardedConversation(message, fresh.messages.first().seq)
                if (earlier.messages.isEmpty()) break
                fresh = fresh.copy(messages = earlier.messages + fresh.messages, hasMore = earlier.hasMore); loadedPages++
            }
            oldest = fresh.messages.firstOrNull()?.seq; conversation = fresh
        } catch (reason: Throwable) { if (reason is CancellationException) throw reason; conversation = null; error = friendlyError(reason, "Conversation is unavailable.") }
        finally { loading = false }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = SurfaceRaised) {
        Column(Modifier.fillMaxWidth().swipeCancelsPresses().heightIn(max = 660.dp).verticalScroll(rememberScrollState()).padding(18.dp).semantics { paneTitle = "Forwarded conversation" }, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text("Forwarded conversation", Modifier.semantics { heading() }, fontWeight = FontWeight.Bold, fontSize = 16.sp)
            val root = if (conversation != null) conversation?.root else if (error == null) message.forward?.message else null
            root?.let { SharedOriginal(it) }
            if (conversation?.hasMore == true) TextButton({ pages++ }, enabled = !loading, shape = MaterialTheme.shapes.small) { Text("Load older replies") }
            conversation?.messages?.forEach { reply -> key(reply.id) { SharedOriginal(reply) } }
            if (root == null && !loading && error == null) Text("Original conversation unavailable.", color = TextMuted)
            if (conversation?.messages?.isEmpty() == true && conversation?.root != null) Text("No replies yet.", color = TextMuted)
            error?.let { Text(it, color = ErrorText); TextButton({ attempt++ }, shape = MaterialTheme.shapes.small) { Text("Retry") } }
        }
    }
}
