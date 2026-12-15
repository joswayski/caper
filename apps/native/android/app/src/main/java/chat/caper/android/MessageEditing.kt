package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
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
private fun draftAtEnd(text: String) = TextFieldValue(text, TextRange(text.length))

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

@Composable internal fun MessageEditorDialog(message: ChatMessage, viewModel: CaperViewModel, close: () -> Unit) {
    var baseline by remember(message.id) { mutableStateOf(message) }
    var draft by remember(message.id) { mutableStateOf(draftAtEnd(message.content.text)) }
    var removedIds by remember(message.id) { mutableStateOf(emptySet<String>()) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val field = remember { FocusRequester() }
    val existingAttachments = baseline.content.attachments
    val keptAttachments = existingAttachments.filterNot { it.id in removedIds }
    fun save() {
        if (saving || !validEditText(draft.text, keptAttachments.size)) return
        saving = true; error = null
        val attachmentsArg = if (removedIds.isNotEmpty()) keptAttachments else null
        scope.launch {
            try { viewModel.editMessage(baseline, draft.text, attachmentsArg); close() }
            catch (failure: CancellationException) { throw failure }
            catch (failure: Exception) { error = friendlyError(failure, "Edit could not be saved. Your draft is kept.") }
            finally { saving = false }
        }
    }
    Dialog(onDismissRequest = { if (!saving) close() }) {
        // Runs in the dialog's own composition, once the field is attached.
        LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
        Surface(Modifier.swipeCancelsPresses(), color = SurfaceRaised, shape = DialogShape, border = BorderStroke(1.dp, Border)) {
            Column(Modifier.padding(20.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text("Edit message", style = MaterialTheme.typography.titleLarge)
                    Text("Previous versions remain visible to people who can read this message.", color = TextMuted, fontSize = 12.sp)
                }
                EmojiTextField(draft, { draft = it }, Modifier.fillMaxWidth().heightIn(min = 140.dp, max = 300.dp).focusRequester(field), placeholder = { Text("Message") }, readOnly = saving,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences))
                val count = draft.text.codePointCount(0, draft.text.length)
                if (count >= 3000) Text("${"%,d".format(java.util.Locale.US, count)} / 4,000", color = counterTone(count), fontSize = 12.sp, style = TabularNumbers)
                if (existingAttachments.isNotEmpty()) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        existingAttachments.forEach { file ->
                            val removed = file.id in removedIds
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(
                                    file.name,
                                    Modifier.weight(1f),
                                    color = if (removed) TextMuted else Text,
                                    fontSize = 13.sp,
                                    maxLines = 1,
                                    textDecoration = if (removed) androidx.compose.ui.text.style.TextDecoration.LineThrough else null,
                                )
                                TextButton(
                                    onClick = { removedIds = if (removed) removedIds - file.id else removedIds + file.id },
                                    enabled = !saving,
                                    shape = MaterialTheme.shapes.small,
                                    colors = neutralTextButtonColors(),
                                ) { Text(if (removed) "Restore" else "Remove") }
                            }
                        }
                    }
                }
                error?.let { Text(it, color = ErrorText); TextButton(enabled = !saving, onClick = {
                    saving = true; error = null
                    scope.launch {
                        try {
                            baseline = viewModel.reloadMessage(baseline)
                            draft = draftAtEnd(baseline.content.text)
                            removedIds = emptySet()
                            runCatching { field.requestFocus() }
                        }
                        catch (failure: CancellationException) { throw failure }
                        catch (failure: Exception) { error = friendlyError(failure, "Couldn’t load the latest version.") }
                        finally { saving = false }
                    }
                }, shape = MaterialTheme.shapes.small) { Text("Discard draft and load latest") } }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    TextButton(close, enabled = !saving, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
                    Spacer(Modifier.width(8.dp))
                    Button(::save, enabled = !saving && validEditText(draft.text, keptAttachments.size), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel("Save changes", "Saving…", saving) }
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
