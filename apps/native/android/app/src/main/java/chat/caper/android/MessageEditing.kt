package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import chat.caper.android.data.*
import chat.caper.android.model.*
import chat.caper.android.ui.*
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** The draft with the caret after its last character, where editing continues. */
internal fun draftAtEnd(text: String) = TextFieldValue(text, TextRange(text.length))

/**
 * Up in an empty composer edits the viewer's newest message in that composer's conversation, as on
 * web: the channel timeline's rows (top-level messages and replies also sent to the channel), or the
 * thread [threadRootId]'s root and replies. Oldest first, as the history is kept.
 */
internal fun lastEditableMessage(messages: List<ChatMessage>, authorId: String?, threadRootId: String? = null): ChatMessage? {
    if (authorId == null) return null
    return messages.lastOrNull { message ->
        val here = if (threadRootId != null) message.id == threadRootId || message.threadRootId == threadRootId
            else message.threadRootId == null || message.broadcast
        here && message.author.id == authorId && message.deletedAt == null && message.forward == null && message.call == null && !isJoin(message)
    }
}

/** Recessed concentric "Editing message" banner docked above the composer, matching `ReplyDraft`. */
@Composable internal fun EditDraftBanner(
    edit: ComposerEditState,
    blockedIds: Set<String> = emptySet(),
    viewerId: String? = null,
    onCancel: () -> Unit,
    onReload: () -> Unit,
    onRemoveGif: () -> Unit = {},
) {
    val innerShape = RoundedCornerShape(12.dp)
    Box(
        Modifier.fillMaxWidth().padding(bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite }
            .clip(ComposerShape).background(SurfaceComposer).border(1.dp, Border, ComposerShape).padding(8.dp),
    ) {
        Column(
            Modifier.fillMaxWidth().clip(innerShape).background(SurfaceConversation).border(1.dp, Border, innerShape)
                .padding(start = 10.dp, end = 4.dp, top = 5.dp, bottom = 5.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(painterResource(R.drawable.lucide_pencil), null, Modifier.size(14.dp), tint = TerracottaBright)
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) { append("Editing message") }
                        append(if (edit.saving) " · Saving…" else " · Previous versions remain visible")
                    },
                    Modifier.weight(1f), color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                val interactions = remember { MutableInteractionSource() }
                IconButton(onCancel, Modifier.size(36.dp), enabled = !edit.saving, interactionSource = interactions) {
                    Icon(painterResource(R.drawable.lucide_x), "Cancel editing", Modifier.size(16.dp).iconMotion(IconMotion.Close, interactions), tint = TextMuted)
                }
            }
            edit.message.replyTo?.let { reply ->
                val hidden = reply.author.id in blockedIds && reply.author.id != viewerId
                HorizontalDivider(Modifier.padding(end = 6.dp), color = Border)
                Row(
                    Modifier.fillMaxWidth().padding(end = 6.dp, top = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(painterResource(R.drawable.lucide_reply), null, Modifier.size(13.dp), tint = TextMuted)
                    val raw = (reply.fullText ?: reply.text).trim()
                    val excerpt = when {
                        hidden -> ""
                        raw.isNotEmpty() -> raw
                        reply.gif != null -> if (reply.gif.kind == "sticker") "Sticker" else "GIF"
                        reply.hasAttachments -> "Attachment"
                        else -> "Message"
                    }
                    Text(
                        buildAnnotatedString {
                            append("Replying to ")
                            withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) {
                                append(if (hidden) "blocked message" else reply.author.name)
                            }
                            if (excerpt.isNotEmpty()) append(" · $excerpt")
                        },
                        Modifier.weight(1f), color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            edit.gif?.let { gif ->
                val kind = if (gif.kind == "sticker") "Sticker" else "GIF"
                val title = gif.title.trim()
                val label = if (title.isEmpty()) kind else "$kind: $title"
                Row(
                    Modifier.padding(end = 6.dp, top = 2.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(SurfaceRaised)
                        .border(1.dp, Border, RoundedCornerShape(8.dp))
                        .padding(start = 8.dp, end = 2.dp, top = 2.dp, bottom = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(label, color = Text, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 220.dp))
                    IconButton(onRemoveGif, Modifier.size(28.dp), enabled = !edit.saving) {
                        Icon(painterResource(R.drawable.lucide_x), "Remove $kind", Modifier.size(14.dp), tint = TextMuted)
                    }
                }
            }
            edit.error?.let { message ->
                Text(message, color = ErrorText, fontSize = 12.sp)
                TextButton(onReload, enabled = !edit.saving, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) {
                    Text("Discard draft and load latest", fontSize = 12.sp)
                }
            }
        }
    }
}

/** Confirms deleting; on success the tombstone replaces the message at once, like a saved edit. */
@Composable internal fun DeleteMessageDialog(message: ChatMessage, viewModel: CaperViewModel, close: () -> Unit) {
    var working by remember(message.id) { mutableStateOf(false) }
    var error by remember(message.id) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    // As web and ConfirmDialog: Cancel takes the initial focus, so Enter never confirms.
    val cancelFocus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { cancelFocus.requestFocus() } }
    CaperDialog("Delete message?", { if (!working) close() }, busy = working) {
        Text("This removes the message for everyone. This can’t be undone.", color = TextMuted)
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, Modifier.focusRequester(cancelFocus), enabled = !working, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button({
                working = true; error = null
                scope.launch {
                    try { viewModel.deleteMessage(message); close() }
                    catch (failure: CancellationException) { throw failure }
                    catch (failure: Exception) { error = friendlyError(failure, "Couldn’t delete the message. Try again.") }
                    finally { working = false }
                }
            }, enabled = !working, shape = MaterialTheme.shapes.small, colors = ButtonDefaults.buttonColors(containerColor = Danger)) { PendingLabel("Delete", "Deleting…", working) }
        }
    }
}

@Composable internal fun MessageHistoryDialog(message: ChatMessage, viewModel: CaperViewModel, close: () -> Unit) {
    var versions by remember(message.id) { mutableStateOf(emptyList<MessageVersion>()) }
    var more by remember { mutableStateOf(false) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var selected by remember { mutableStateOf<Int?>(null) }
    var menu by remember { mutableStateOf(false) }
    var request by remember { mutableStateOf(0) }
    val scope = rememberCoroutineScope()
    suspend fun load(older: Boolean) {
        val currentRequest = ++request
        loading = true; error = null
        try {
            val page = viewModel.messageVersions(message, if (older) versions.lastOrNull()?.revision else null)
            if (currentRequest != request) return
            versions = if (older) (versions + page.versions).distinctBy { it.revision } else page.versions
            more = page.hasMore
            if (!older) selected = null
        } catch (failure: CancellationException) { throw failure }
        catch (failure: Exception) { if (currentRequest == request) error = friendlyError(failure, "Message history could not be loaded.") }
        finally { if (currentRequest == request) loading = false }
    }
    LaunchedEffect(message.id, message.revision) { load(false) }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.swipeCancelsPresses().fillMaxWidth(.95f).widthIn(max = 880.dp).fillMaxHeight(.9f), color = SurfaceRaised, shape = DialogShape, border = BorderStroke(1.dp, Border)) {
            Column {
            // The heading stays above its own scrolling body, as in the app's other dialogs.
            Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Message history", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton(close, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Close") }
            }
            HorizontalDivider(color = Border)
            Column(Modifier.verticalScroll(rememberScrollState()).padding(18.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("${message.author.name} · Previous versions are retained.", color = TextMuted, fontSize = 12.sp)
                versions.firstOrNull()?.let { current ->
                    if (versions.size > 1) VersionComparison(versions[1], current, true)
                    else { Text("Original version"); Text(current.content.text) }
                }
                if (versions.size > 1) {
                    HorizontalDivider(color = Border)
                    Text("View previous versions")
                    Box {
                        OutlinedButton({ menu = true }, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) { Text(selected?.let { "Version $it" } ?: "Choose an earlier version…") }
                        DropdownMenu(menu, { menu = false }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                            DropdownMenuItem(text = { Text("Choose an earlier version…") }, onClick = { selected = null; menu = false }, leadingIcon = { MenuItemIcon(R.drawable.lucide_history) })
                            versions.drop(1).forEach { item ->
                                DropdownMenuItem(text = { Text(versionLabel(item)) }, onClick = { selected = item.revision; menu = false }, leadingIcon = { MenuItemIcon(R.drawable.lucide_history) })
                            }
                        }
                    }
                    versions.find { it.revision == selected }?.let { version ->
                        val previous = versions.find { it.revision == version.revision - 1 }
                        if (previous != null) VersionComparison(previous, version)
                        else {
                            Text(if (version.revision == 1) "Original version" else "Version ${version.revision}")
                            Text(version.content.text, fontFamily = FontFamily.Monospace)
                            if (version.revision > 1 && more) Text("Load older versions to compare this change.", color = TextMuted)
                        }
                    }
                }
                if (loading) Text("Loading versions…", color = TextMuted)
                error?.let { Text(it, color = ErrorText); TextButton(enabled = !loading, onClick = { scope.launch { load(versions.isNotEmpty()) } }, shape = MaterialTheme.shapes.small) { Text("Retry") } }
                if (more && error == null) TextButton(enabled = !loading, onClick = { scope.launch { load(true) } }, shape = MaterialTheme.shapes.small) { Text("Load older versions") }
            }
            }
        }
    }
}

private fun versionLabel(version: MessageVersion): String {
    val date = runCatching {
        val at = Instant.parse(version.createdAt).atZone(ZoneId.systemDefault())
        // The date follows the date format (the locale's short date for Automatic), the time the time format.
        "${numericDate(at)}, ${clockTime(at)}"
    }.getOrDefault(version.createdAt)
    return "${if (version.revision == 1) "Original version" else "Version ${version.revision}"} · $date"
}

@Composable private fun VersionComparison(before: MessageVersion, after: MessageVersion, current: Boolean = false) {
    val diff = remember(before, after) { messageDiff(before.content.text, after.content.text) }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        listOf(Triple(before, diff.first, if (current) "Previous version" else "Before"), Triple(after, diff.second, if (current) "Current version" else "After")).forEachIndexed { index, (version, tokens, label) ->
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(label, style = MaterialTheme.typography.titleSmall)
                Text(versionLabel(version), color = TextMuted, fontSize = 10.sp)
                Text(buildAnnotatedString {
                    tokens.forEach { token ->
                        withStyle(SpanStyle(background = if (token.changed) (if (index == 0) Terracotta else CaperGreen).copy(alpha = .3f) else Color.Transparent)) { append(token.text) }
                    }
                }, fontFamily = FontFamily.Monospace, fontSize = 12.sp)
            }
        }
    }
}
