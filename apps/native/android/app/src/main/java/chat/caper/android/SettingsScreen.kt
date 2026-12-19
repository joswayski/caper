package chat.caper.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.accountLevelOptions
import chat.caper.android.data.friendlyError
import chat.caper.android.data.isReleaseRevision
import chat.caper.android.model.AppUiState
import chat.caper.android.model.ChatAuthor
import chat.caper.android.model.TypingStatus
import chat.caper.android.ui.*
import chat.caper.android.voice.VoiceState
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** The Settings screen's pages: Settings itself, then one per section. */
internal enum class SettingsPage(val title: String) {
    Root("Settings"),
    Appearance("Appearance"),
    Notifications("Notifications"),
    Audio("Voice & audio"),
    Privacy("Privacy & blocked accounts"),
    About("About"),
}

/**
 * The one Settings screen, opened from the account bar's gear: a full screen over the app with
 * Profile, the Appearance, Notifications, Voice & audio, Privacy & blocked accounts and About
 * pages, and Log out. Back returns from a page to Settings, and from Settings to the app. Edit
 * profile, What’s new and the audio panels open as dialogs above it, so closing one comes back here.
 */
@Composable internal fun SettingsScreen(
    state: AppUiState,
    voice: VoiceState,
    viewModel: CaperViewModel,
    page: SettingsPage,
    showPage: (SettingsPage) -> Unit,
    close: () -> Unit,
    editProfile: () -> Unit,
    openWhatsNew: () -> Unit,
    openAudioPanel: (AudioPanel) -> Unit,
) {
    val back = { if (page == SettingsPage.Root) close() else showPage(SettingsPage.Root) }
    BackHandler(onBack = back)
    val signedIn = state.account != null
    // Signed-in pages have nothing to show to a guest.
    if (!signedIn && (page == SettingsPage.Notifications || page == SettingsPage.Privacy)) LaunchedEffect(Unit) { showPage(SettingsPage.Root) }
    Surface(Modifier.fillMaxSize().semantics { paneTitle = page.title }, color = Surface) {
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
            Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(back, Modifier.size(48.dp)) {
                    Icon(painterResource(R.drawable.lucide_chevron_left), if (page == SettingsPage.Root) "Close Settings" else "Back to Settings", Modifier.size(20.dp), tint = Text)
                }
                Text(page.title, Modifier.weight(1f).semantics { heading() }, fontSize = 17.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            HorizontalDivider(color = Border)
            // Each page arrives with a short slide; going back is instant.
            key(page) {
                Box(Modifier.weight(1f).fillMaxWidth().entrance(MOTION_BASE, dx = if (page == SettingsPage.Root) 0.dp else 16.dp), contentAlignment = Alignment.TopCenter) {
                    Column(
                        Modifier.widthIn(max = 640.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 18.dp, vertical = 16.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        when (page) {
                            SettingsPage.Root -> SettingsRoot(state, viewModel, showPage, close, editProfile)
                            SettingsPage.Appearance -> AppearanceSettings()
                            SettingsPage.Notifications -> if (signedIn) NotificationSettingsSection(state, viewModel)
                            SettingsPage.Audio -> VoiceAudioSettings(state, voice, openAudioPanel)
                            SettingsPage.Privacy -> if (signedIn) PrivacySettingsSection(state, viewModel)
                            SettingsPage.About -> AboutSettings(openWhatsNew, viewModel::reportSquishes)
                        }
                    }
                }
            }
            // About's legal links rest at the bottom of the screen, under its scrolling content.
            if (page == SettingsPage.About) AboutLegalLinks(Modifier.widthIn(max = 640.dp).fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp).align(Alignment.CenterHorizontally))
        }
    }
}

@Composable private fun SettingsRoot(
    state: AppUiState,
    viewModel: CaperViewModel,
    showPage: (SettingsPage) -> Unit,
    close: () -> Unit,
    editProfile: () -> Unit,
) {
    val account = state.account
    if (account != null) {
        Surface(color = SurfaceRaised, shape = CardShape, border = BorderStroke(1.dp, Border)) {
            Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                SettingLabel("Account")
                val name = account.displayName?.takeIf { it.isNotBlank() } ?: account.username.orEmpty()
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Avatar(name, 52.dp, avatarId = account.avatarId, avatarAsset = account.avatarAsset, avatarUrl = account.avatarUrl)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(name, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        account.username?.takeIf { it.isNotBlank() }?.let { Text("@$it", color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    }
                    OutlinedButton(editProfile, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
                        Text("Edit profile", color = Text)
                    }
                }
                HorizontalDivider(color = Border)
                TypingStatusSettings(name, viewModel)
            }
        }
    }

    Surface(color = SurfaceRaised, shape = CardShape, border = BorderStroke(1.dp, Border)) {
        Column(Modifier.fillMaxWidth()) {
            SettingsRow("Appearance", CaperThemeStore.active.name) { showPage(SettingsPage.Appearance) }
            if (account != null) {
                HorizontalDivider(color = Border)
                val settings = state.notificationSettings
                val dnd = rememberDndLabel(settings?.pausedUntil)
                val level = settings?.let { loaded -> accountLevelOptions.firstOrNull { it.first == loaded.level }?.second }
                SettingsRow("Notifications", dnd?.let { "Do Not Disturb · $it" } ?: level) { showPage(SettingsPage.Notifications) }
            }
            HorizontalDivider(color = Border)
            SettingsRow("Voice & audio", "Devices, volumes, and mic check") { showPage(SettingsPage.Audio) }
            if (account != null) {
                HorizontalDivider(color = Border)
                SettingsRow("Privacy & blocked accounts", null) { showPage(SettingsPage.Privacy) }
            }
            HorizontalDivider(color = Border)
            SettingsRow("About", if (isReleaseRevision(BuildConfig.SOURCE_REVISION)) "Version ${BuildConfig.VERSION_NAME}" else "Development build") {
                showPage(SettingsPage.About)
            }
        }
    }

    Spacer(Modifier.height(4.dp))
    if (account != null) OutlinedButton({ if (!state.loggingOut) { close(); viewModel.logout() } }, Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
        Text(if (state.loggingOut) "Logging out…" else "Log out", color = ErrorText)
    } else OutlinedButton({ close(); viewModel.showLogin() }, Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
        Text("Sign in", color = Text)
    }
}

/**
 * "Typing status": up to 3 emoji and the word that replaces "typing" when others see you type
 * ("Rose is yapping…"), with a live preview of the row. Saves with its Save button; Reset clears it.
 */
@Composable private fun TypingStatusSettings(name: String, viewModel: CaperViewModel) {
    val scope = rememberCoroutineScope()
    var saved by remember { mutableStateOf<TypingStatus?>(null) }
    var emojis by remember { mutableStateOf(emptyList<String>()) }
    var verb by remember { mutableStateOf("") }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var picking by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    fun show(status: TypingStatus) { saved = status; emojis = status.emojis.take(TYPING_STATUS_EMOJI_MAX); verb = status.verb.orEmpty() }
    LaunchedEffect(attempt) {
        error = null
        try { show(viewModel.typingStatus()) }
        catch (failure: CancellationException) { throw failure }
        catch (failure: Throwable) { error = friendlyError(failure, "Couldn’t load your typing status.") }
    }
    val draft = TypingStatus(emojis, verb.trim().ifEmpty { null })
    val changed = saved != null && draft != saved
    val editable = saved != null && !saving
    fun save(next: TypingStatus) {
        saving = true; error = null; notice = null
        scope.launch {
            try { show(viewModel.setTypingStatus(next)); notice = "Saved." }
            catch (failure: CancellationException) { throw failure }
            catch (failure: Throwable) { error = friendlyError(failure, "Couldn’t save your changes. Try again.") }
            finally { saving = false }
        }
    }

    SettingLabel("Typing status")
    Text("Add up to 3 emoji or replace “typing” with your own word.", color = TextMuted, fontSize = 12.sp)
    val preview = typingIndicator(listOf(ChatAuthor("preview", name, isGuest = false, typingStatus = draft)))
    Row(Modifier.fillMaxWidth().heightIn(min = 24.dp).clearAndSetSemantics { contentDescription = "Preview: ${preview.label}" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        TypingIndicatorContent(preview)
    }
    Text("Emoji (up to $TYPING_STATUS_EMOJI_MAX)", color = TextMuted, fontSize = 12.sp)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        emojis.forEachIndexed { index, emoji ->
            OutlinedButton({ emojis = emojis.filterIndexed { at, _ -> at != index } }, Modifier.heightIn(min = 48.dp).semantics { contentDescription = "Remove $emoji" },
                enabled = editable, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors(),
                contentPadding = PaddingValues(horizontal = 10.dp)) {
                EmojiImage(emoji, null, Modifier.size(20.dp))
                Spacer(Modifier.width(6.dp))
                Icon(painterResource(R.drawable.lucide_x), null, Modifier.size(12.dp), tint = TextMuted)
            }
        }
        if (emojis.size < TYPING_STATUS_EMOJI_MAX) OutlinedButton({ picking = true }, Modifier.size(48.dp), enabled = editable,
            shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors(), contentPadding = PaddingValues(0.dp)) {
            Icon(painterResource(R.drawable.lucide_smile_plus), "Add a typing emoji", Modifier.size(18.dp))
        }
    }
    OutlinedTextField(verb, { verb = it.take(TYPING_STATUS_VERB_MAX) }, Modifier.fillMaxWidth(), enabled = editable, singleLine = true,
        label = { Text("Custom word") }, placeholder = { Text("typing") },
        supportingText = { Text("${verb.length}/$TYPING_STATUS_VERB_MAX", color = TextMuted) })
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Button({ save(draft) }, Modifier.heightIn(min = 48.dp), enabled = changed && !saving, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
            Text(if (saving) "Saving…" else "Save")
        }
        saved?.takeIf { it.emojis.isNotEmpty() || it.verb != null }?.let {
            TextButton({ save(TypingStatus(emptyList(), null)) }, Modifier.heightIn(min = 48.dp), enabled = !saving,
                shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Reset") }
        }
        notice?.takeIf { !changed }?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 12.sp) }
    }
    if (saved == null && error == null) Text("Loading…", color = TextMuted, fontSize = 12.sp)
    error?.let {
        Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp)
        if (saved == null) TextButton({ attempt++ }, shape = MaterialTheme.shapes.small) { Text("Retry") }
    }
    if (picking) EmojiPicker({ picking = false }, title = "Add a typing emoji") { emoji ->
        emojis = (emojis + emoji).take(TYPING_STATUS_EMOJI_MAX)
        picking = false
    }
}

@Composable private fun SettingsRow(title: String, detail: String?, open: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClick = open)
        .padding(horizontal = 14.dp, vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(title, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
        detail?.let { Text(it, color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
    Icon(painterResource(R.drawable.lucide_chevron_right), null, Modifier.size(16.dp), tint = TextMuted)
}
