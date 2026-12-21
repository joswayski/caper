package chat.caper.android

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.enableEdgeToEdge
import androidx.activity.compose.setContent
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.Crossfade
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.focusable
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.animation.core.snap
import kotlin.math.roundToInt
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListLayoutInfo
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.grid.items as gridItems
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.zIndex
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.mimeTypes
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.platform.LocalView
import chat.caper.android.data.customEmojiKey
import chat.caper.android.data.customEmojiLabel
import chat.caper.android.data.customEmojiMatches
import chat.caper.android.data.WhatsNewSnapshot
import chat.caper.android.data.AttachCapacity
import chat.caper.android.data.AttachmentPolicy
import chat.caper.android.data.VoiceMessages
import chat.caper.android.data.isVoiceMessage
import chat.caper.android.data.FileDrop
import chat.caper.android.data.LinkRange
import chat.caper.android.data.resendLimitHint
import chat.caper.android.data.RESENT_CODE_STATUS
import chat.caper.android.data.TimelineEntry
import chat.caper.android.data.channelKey
import chat.caper.android.data.channelMuted
import chat.caper.android.data.hidesChannel
import chat.caper.android.data.directKey
import chat.caper.android.data.directMuted
import chat.caper.android.data.inheritedLevel
import chat.caper.android.data.muteActive
import chat.caper.android.data.override
import chat.caper.android.data.spaceKey
import chat.caper.android.data.spaceMuted
import chat.caper.android.data.OwnStatus
import chat.caper.android.data.ownStatus
import chat.caper.android.data.shownPresence
import chat.caper.android.data.validEditText
import chat.caper.android.data.directUnread
import chat.caper.android.data.collapsesFor
import chat.caper.android.data.groupBlocked
import chat.caper.android.data.groupsWithPrevious
import chat.caper.android.data.isJoin
import chat.caper.android.data.currentMemberPages
import chat.caper.android.data.shownMembers
import chat.caper.android.data.CallRecordTone
import chat.caper.android.data.callRecordLine
import chat.caper.android.data.messageLinkRanges
import chat.caper.android.data.resendLabel
import chat.caper.android.data.resendSecondsLeft
import chat.caper.android.data.mainDirects
import chat.caper.android.data.messageRequests
import chat.caper.android.data.withFreshUrls
import chat.caper.android.data.ADMIN_BADGE
import chat.caper.android.data.CAPER_TEAM_NOTIFIED
import chat.caper.android.data.CAPER_DM_EMPTY_NOTE
import chat.caper.android.data.notifiesCaperTeam
import chat.caper.android.data.visitTitle
import chat.caper.android.data.DateFormatStore
import chat.caper.android.data.clockTime
import chat.caper.android.data.rememberHour24
import chat.caper.android.data.shortClockTime
import chat.caper.android.data.DateOrder
import chat.caper.android.data.fullDate
import chat.caper.android.data.numericDate
import chat.caper.android.model.*
import chat.caper.android.push.CaperNotifications
import chat.caper.android.push.IncomingCalls
import chat.caper.android.ui.*
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceState
import chat.caper.android.voice.sharers
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** First character of a name, whole even when it is an emoji (a surrogate pair). */
internal fun initialOf(name: String): String {
    val trimmed = name.trim()
    return if (trimmed.isEmpty()) "" else trimmed.substring(0, trimmed.offsetByCodePoints(0, 1)).uppercase()
}

class MainActivity : ComponentActivity() {
    private val viewModel: CaperViewModel by viewModels()
    private val dailyBranding by lazy { DailyBrandingAvatar(applicationContext) }
    private var brandingJob: Job? = null
    private var brandingAvatar by mutableStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Edge to edge on every API level, as Android 15+ already enforces: the root pads for the
        // system bars and the keyboard itself, with light bar icons over the dark app.
        val bars = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        // The emoji catalog (~700 KB) and mascot vectors (~513 KB) are read off the main thread
        // while the account loads so the first frame never stalls UI composition.
        lifecycleScope.launch(kotlinx.coroutines.Dispatchers.Default) {
            EmojiArtwork.catalog(applicationContext)
            AvatarArtwork.preload(applicationContext)
        }
        // A recreated activity or a relaunch from Recents must not reopen an old tap or link.
        if (savedInstanceState == null) openFromIntent(intent)
        setContent { CompositionLocalProvider(LocalBrandAvatar provides brandingAvatar) { CaperTheme { CaperApp(viewModel) } } }
    }
    // Any touch or key counts as using Caper here, so this phone (not another device) alerts.
    override fun onUserInteraction() { super.onUserInteraction(); viewModel.reportActivity() }
    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); setIntent(intent); openFromIntent(intent) }
    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW ||
            level == android.content.ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
            EmojiArtwork.trimMemory()
            AvatarArtwork.trimMemory()
            AttachDrawerCache.trimMemory()
            AttachmentImages.trimMemory(this)
            VoiceCallService.releaseIdleSoundsNow()
            viewModel.trimMemory()
        }
    }
    // Type to compose, as on Win32: a hardware key no field took (nothing has focus, as after a
    // click on the history) types into the composer. Activity only calls onKeyDown for keys no
    // view consumed (overriding dispatchKeyEvent trips lint's RestrictedApi check).
    override fun onKeyDown(keyCode: Int, event: android.view.KeyEvent): Boolean {
        // The navigation keys and Escape, when no Compose node has focus to take them.
        if (navigationKey(event, viewModel, this) || escapeMarksRead(event, viewModel)) return true
        if (!event.isCtrlPressed && !event.isAltPressed && !event.isMetaPressed) {
            val character = event.unicodeChar
            if (character != 0 && !Character.isISOControl(character) &&
                viewModel.typeToCompose(String(Character.toChars(character)))) return true
        }
        return super.onKeyDown(keyCode, event)
    }

    /** A notification tap, an invite link from the manifest's VIEW filters, or a share from [ShareActivity]. */
    private fun openFromIntent(intent: Intent) {
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (intent.action == IncomingShare.ACTION) { IncomingShare.from(intent, packageName)?.let(viewModel::receiveShare); return }
        openFromNotification(intent)
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let { viewModel.openInviteLink(it); viewModel.openMessageLink(it) }
    }

    private fun openFromNotification(intent: Intent) {
        viewModel.openFromNotification(
            intent.getStringExtra(CaperNotifications.EXTRA_CONVERSATION_ID),
            intent.getStringExtra(CaperNotifications.EXTRA_SPACE_ID),
            intent.getStringExtra(CaperNotifications.EXTRA_CHANNEL_ID),
            intent.getStringExtra(CaperNotifications.EXTRA_KIND),
            intent.getStringExtra(CaperNotifications.EXTRA_MESSAGE_ID),
            intent.getStringExtra(CaperNotifications.EXTRA_THREAD_ROOT_ID),
        )
        // An incoming call's Accept: the DM opens (above), then its call is joined.
        if (intent.getBooleanExtra(IncomingCalls.EXTRA_ACCEPT_CALL, false))
            intent.getStringExtra(CaperNotifications.EXTRA_CONVERSATION_ID)?.let(viewModel::requestCallJoin)
    }

    override fun onStart() {
        super.onStart()
        viewModel.setForeground(true)
        VoiceCallService.setForeground(true)
    }

    override fun onStop() {
        viewModel.setForeground(false)
        VoiceCallService.setForeground(false)
        VoicePlayback.releaseOnStop()
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        if (BuildConfig.FIXTURE_MODE) return
        brandingJob?.cancel()
        brandingJob = lifecycleScope.launch {
            while (isActive) {
                brandingAvatar = dailyBranding.update()
                delay(15 * 60 * 1000L)
            }
        }
    }

    override fun onPause() {
        brandingJob?.cancel()
        brandingJob = null
        super.onPause()
    }
}

private sealed interface Overlay {
    data object CreateSpace : Overlay
    data object JoinInvite : Overlay
    /** "Join with invite link" for a link opened from another app, already loading its preview. */
    data class OpenedInviteLink(val request: InviteLinkRequest) : Overlay
    data class Invitation(val space: Space) : Overlay
    /** The one-time offer to join the official Caper space ([AppUiState.officialOffer]). */
    data object OfficialOffer : Overlay
    data object ManageSpace : Overlay
    data class InvitePeople(val initialChannelId: String? = null) : Overlay
    /** [category]: the new channel is listed under it. */
    data class CreateChannel(val category: String? = null) : Overlay
    /** Create a category, or edit [category]. */
    data class EditCategory(val category: ChannelCategory? = null) : Overlay
    data object StartDirect : Overlay
    /** A group DM's name and members, by conversation ID so it follows the listed copy. */
    data class GroupSettings(val id: String) : Overlay
    data class LeaveGroup(val id: String) : Overlay
    data class ManageChannel(val channel: Channel) : Overlay
    data class LeaveChannel(val channel: Channel) : Overlay
    data object LeaveSpace : Overlay
    data object Profile : Overlay
    /** Opens the Settings screen. It is kept apart from the overlay, so dialogs opened from it return to it. */
    data object Settings : Overlay
    data class WhatsNew(val snapshot: WhatsNewSnapshot? = null, val automatic: Boolean = false) : Overlay
    data class AudioPanelOverlay(val panel: AudioPanel) : Overlay
}

/** A join waiting for permission and authorization: a space channel's voice, or with a null [spaceId] a DM's call. */
internal data class VoiceJoinIntent(
    val channelId: String,
    val spaceId: String?,
    val channelName: String,
    val spaceName: String,
    val displayName: String,
    val accountId: String?,
    val accountEpoch: Long,
    val demo: Boolean,
    val controlEpoch: Long,
    val joinStartedAt: Long = System.currentTimeMillis(),
) {
    fun isCurrent(state: AppUiState, currentAccountEpoch: Long, freshChannelIds: Set<String>? = null): Boolean =
        state.screen == SessionScreen.Home && state.account?.id == accountId && currentAccountEpoch == accountEpoch &&
            // A DM you can call, wherever you are; a joined channel of the open space; or the visited space channel (feedback team).
            (if (spaceId == null) !demo && state.directConversations.any { it.id == channelId && it.callable(state.account?.id, state.blockedIds) }
            else state.selectedSpace?.let { detail ->
                detail.space.id == spaceId && detail.space.demo == demo && detail.channels.any { it.id == channelId && it.joined }
            } == true || !demo && state.visit?.let { !it.direct && it.spaceId == spaceId && it.channelId == channelId } == true) &&
            channelId !in state.deniedVoiceChannels &&
            (freshChannelIds == null || channelId in freshChannelIds)
}

@Composable private fun CaperApp(viewModel: CaperViewModel) {
    // Every link tap goes through the UriHandler: Caper message links open in place, the rest in the browser.
    val system = LocalUriHandler.current
    val handler = remember(system) {
        object : UriHandler {
            override fun openUri(uri: String) {
                if (chat.caper.android.data.messageLink(uri) != null) viewModel.openMessageLink(uri) else system.openUri(uri)
            }
        }
    }
    val links = remember(viewModel, handler) { MessageLinks(viewModel::resolveMessageLink, handler::openUri) }
    val appContext = LocalContext.current
    val reduced = observeReducedMotion()
    val timeFormat = chat.caper.android.data.TimeFormatStore.format
    val hour24 = remember(appContext, timeFormat) { chat.caper.android.data.TimeFormatStore.hour24(appContext) }
    CompositionLocalProvider(
        LocalUriHandler provides handler,
        LocalMessageLinks provides links,
        LocalReducedMotion provides reduced,
        chat.caper.android.data.LocalHour24 provides hour24,
    ) { CaperAppContent(viewModel) }
}

@Composable private fun CaperAppContent(viewModel: CaperViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val voice by VoiceCallService.state.collectAsStateWithLifecycle()
    val whatsNew by viewModel.whatsNew.state.collectAsStateWithLifecycle()
    var overlay by remember { mutableStateOf<Overlay?>(null) }
    val keyboardSheet by viewModel.keyboardSheet.collectAsStateWithLifecycle()
    val keyContext = LocalContext.current
    // The Settings screen and its page; null while closed. Edit profile, What’s new and the audio panels open above it.
    var settingsPage by remember { mutableStateOf<SettingsPage?>(null) }
    SideEffect { viewModel.overlayShown = overlay != null || settingsPage != null }
    // Startup's "fully drawn" (macrobenchmarks, Android vitals): past the brand screen and the first history page.
    androidx.activity.compose.ReportDrawnWhen { state.screen != SessionScreen.Loading && !state.restoring && !state.messagesLoading }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val view = LocalView.current
    val workspaceReady = state.account != null && state.limits != null && !state.restoring &&
        (state.screen == SessionScreen.Home || state.screen is SessionScreen.Spaces)
    // "Update available": whenever the app comes to the front.
    LaunchedEffect(lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { viewModel.phoneUpdate.check() } }
    LaunchedEffect(workspaceReady, lifecycle) {
        if (!workspaceReady) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            // A missing immutable snapshot may be generated after this client ships.
            do {
                viewModel.whatsNew.refresh()
                if (viewModel.whatsNew.state.value.snapshot != null) break
                delay(60_000)
            } while (isActive)
        }
    }
    val windowInfo = androidx.compose.ui.platform.LocalWindowInfo.current
    val voiceIdle = voice.phase == VoiceState.Phase.IDLE || voice.phase == VoiceState.Phase.FAILED
    LaunchedEffect(
        workspaceReady,
        lifecycle,
        whatsNew.unread.isNotEmpty(),
        overlay == null,
        settingsPage == null,
        voiceIdle,
        windowInfo.isWindowFocused,
    ) {
        if (!workspaceReady || whatsNew.unread.isEmpty() || overlay != null || settingsPage != null || !voiceIdle || !windowInfo.isWindowFocused) {
            return@LaunchedEffect
        }
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            delay(500)
            val notes = viewModel.whatsNew.state.value
            val idle = VoiceCallService.state.value.phase.let { it == VoiceState.Phase.IDLE || it == VoiceState.Phase.FAILED }
            if (overlay == null && settingsPage == null && idle && view.hasWindowFocus() && notes.unread.isNotEmpty()) {
                overlay = Overlay.WhatsNew(notes.snapshot?.copy(releases = notes.unread.asReversed()), automatic = true)
            }
        }
    }
    // "Still sharing?" asks over whatever is open; the call notification asks too.
    voice.screenShare?.checkDeadline?.let { ShareCheckDialog(it) }
    LaunchedEffect(whatsNew.snapshot, overlay) {
        val shown = overlay as? Overlay.WhatsNew ?: return@LaunchedEffect
        if (shown.snapshot == null && whatsNew.snapshot != null) overlay = shown.copy(snapshot = whatsNew.snapshot)
    }
    // Web: a space removed elsewhere closes its dialogs; an invitation answered elsewhere closes its prompt.
    LaunchedEffect(state.selectedSpace?.space?.id) {
        if (overlay.let { it == Overlay.ManageSpace || it is Overlay.InvitePeople || it is Overlay.CreateChannel || it is Overlay.EditCategory || it == Overlay.LeaveSpace || it is Overlay.ManageChannel || it is Overlay.LeaveChannel }) overlay = null
    }
    LaunchedEffect(state.invitations) { (overlay as? Overlay.Invitation)?.let { shown -> if (state.invitations.none { it.id == shown.space.id }) overlay = null } }
    // The official space offer waits for the workspace and any open dialog (an opened invite link first), and closes once answered.
    LaunchedEffect(state.officialOffer, overlay, settingsPage, workspaceReady) {
        if (state.officialOffer == null) { if (overlay == Overlay.OfficialOffer) overlay = null }
        else if (overlay == null && settingsPage == null && workspaceReady) overlay = Overlay.OfficialOffer
    }
    var navigationOpen by remember { mutableStateOf(false) }
    // Accepting an invitation or joining by link closes its dialog and, on a phone, the drawer, so the space's conversation shows.
    val joinedSpace: () -> Unit = { overlay = null; navigationOpen = false }
    LaunchedEffect(state.notificationInvitation, state.notificationBrowseSpace, state.selectedSpace?.space?.id) {
        state.notificationInvitation?.let { overlay = Overlay.Invitation(it); viewModel.consumeNotificationInvitation() }
        if (state.notificationBrowseSpace != null && state.notificationBrowseSpace == state.selectedSpace?.space?.id) {
            overlay = null
            navigationOpen = true
            viewModel.consumeNotificationInvitation()
        }
    }

    // Web: closing Settings returns focus to its button.
    val settingsFocus = remember { FocusRequester() }
    var settingsShown by remember { mutableStateOf(false) }
    LaunchedEffect(settingsPage == null) {
        if (settingsShown && settingsPage == null) runCatching { settingsFocus.requestFocus() }
        settingsShown = settingsPage != null
    }

    val homeVisible = state.screen == SessionScreen.Home || state.screen is SessionScreen.Spaces
    // Signing out or losing the workspace closes Settings.
    LaunchedEffect(homeVisible, state.account?.id) { if (!homeVisible) settingsPage = null }
    // An opened invite link (signed in, or once sign-in finishes) takes over whatever dialog is open.
    val openedInviteLink by viewModel.inviteLinkToOpen.collectAsStateWithLifecycle()
    LaunchedEffect(openedInviteLink) {
        openedInviteLink?.let { overlay = Overlay.OpenedInviteLink(it); viewModel.inviteLinkShown(it) }
    }
    // Something shared from another app asks which conversation it goes to.
    val share by viewModel.shareToPlace.collectAsStateWithLifecycle()
    share?.let { shown -> key(shown) { SharePickerSheet(shown, state, viewModel) } }
    // A message link (from another app, a message or a card) opens once Home shows; the API checks access.
    val openedMessageLink by viewModel.messageLinkToOpen.collectAsStateWithLifecycle()
    LaunchedEffect(openedMessageLink) { if (openedMessageLink != null) { overlay = null; viewModel.openPendingMessageLink() } }
    val localLinks = LocalMessageLinks.current
    LaunchedEffect(state.account?.id) { localLinks?.clearCache() }
    Scaffold(containerColor = Blackout) { padding ->
        // The bottom inset Scaffold pads for is part of the keyboard's, so only the rest is added.
        // A finger that slides off a button, row or image never presses it, on every screen.
        // Navigation keys go ahead of the focused field; Escape only once nothing else took it.
        Box(Modifier.fillMaxSize().onPreviewKeyEvent { navigationKey(it.nativeKeyEvent, viewModel, keyContext) }
            .onKeyEvent { escapeMarksRead(it.nativeKeyEvent, viewModel) }.swipeCancelsPresses().padding(padding).consumeWindowInsets(padding).imePadding()) {
        // Settings covers the app: what's underneath leaves the accessibility tree while it is open.
        Box(Modifier.fillMaxSize().then(if (settingsPage != null && homeVisible) Modifier.clearAndSetSemantics {} else Modifier)) {
        CompositionLocalProvider(
            LocalSettingsFocus provides settingsFocus,
            LocalSpaceGlowPaused provides ((settingsPage != null || overlay != null) && homeVisible),
        ) { when (val screen = state.screen) {
                SessionScreen.Loading -> BrandLoading(viewModel::reportSquishes)
                SessionScreen.SignedOut -> LoginScreen(state.busy, state.error, viewModel::requestCode)
                is SessionScreen.Verify -> VerifyScreen(screen, state.busy, state.error, viewModel::showLogin, viewModel::verify, viewModel::resendCode)
                is SessionScreen.Profile -> ProfileScreen(
                    screen.account, state.busy, state.error, null,
                    logout = viewModel::logout, loggingOut = state.loggingOut,
                    submit = viewModel::saveProfile,
                )
                is SessionScreen.Unavailable -> UnavailableScreen(screen, state.loggingOut, state.error, viewModel::retryLoading, viewModel::logout)
                SessionScreen.Home, is SessionScreen.Spaces -> {
                    val reduceMotion = reducedMotion()
                    Crossfade(
                        targetState = state.restoring,
                        animationSpec = if (reduceMotion) snap() else tween(200),
                        label = "brand-loading",
                    ) { restoring ->
                        // Launch stays on the brand screen until the first conversation is ready.
                        if (restoring) BrandLoading(viewModel::reportSquishes)
                        // Web's first-space page: an account with no spaces names one.
                        else if (state.account != null && state.limits != null && state.invitations.isEmpty() &&
                            state.spaces.none { !it.demo } && state.selectedDirectId == null && state.visit == null && !state.feedbackShown && !navigationOpen)
                            FirstSpaceScreen(state, viewModel) { overlay = Overlay.JoinInvite }
                        else HomeScreen(
                            state, voice, navigationOpen, { navigationOpen = it },
                            { if (it == Overlay.Settings) settingsPage = SettingsPage.Root else overlay = it }, viewModel,
                        )
                    }
                }
            } }
            }
            settingsPage?.takeIf { homeVisible }?.let { page ->
                SettingsScreen(
                    state, voice, viewModel, page, { settingsPage = it }, close = { settingsPage = null },
                    editProfile = { overlay = Overlay.Profile },
                    openWhatsNew = { overlay = Overlay.WhatsNew(); viewModel.refreshWhatsNew() },
                    openAudioPanel = { overlay = Overlay.AudioPanelOverlay(it) },
                )
            }
            // Keep the current conversation stable while a space or channel opens.
            if (state.busy && !homeVisible) LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.TopCenter), color = Terracotta)
            // Web's notice sits at the top centre: at the bottom it covered the composer and the
            // account bar's audio controls.
            if (homeVisible) state.error?.let { error ->
                Surface(
                    Modifier.align(Alignment.TopCenter).padding(16.dp).widthIn(max = 560.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    color = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border), shadowElevation = 6.dp,
                ) {
                    Row(Modifier.padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(error, Modifier.weight(1f, fill = false).padding(vertical = 12.dp), color = ErrorText, fontSize = 13.sp)
                        Spacer(Modifier.width(8.dp))
                        TextButton(viewModel::clearError, colors = ButtonDefaults.textButtonColors(contentColor = Text), shape = MaterialTheme.shapes.small) { Text("Dismiss") }
                    }
                }
            }
        }
    }

    if (homeVisible && overlay == null && settingsPage == null) when (keyboardSheet) {
        KeyboardSheet.SWITCHER -> QuickSwitcherDialog(state, viewModel, { viewModel.keyboardSheet.value = null }) { navigationOpen = false }
        KeyboardSheet.SEARCH -> SearchDialog(state, viewModel, { viewModel.keyboardSheet.value = null }) { navigationOpen = false }
        KeyboardSheet.SHORTCUTS -> ShortcutHelpDialog { viewModel.keyboardSheet.value = null }
        null -> {}
    }
    when (val shown = overlay) {
        Overlay.CreateSpace -> CreateSpaceDialog(state.busy, state.error, viewModel::clearError, viewModel, joinedSpace, { overlay = null }) { viewModel.createSpace(it) { overlay = null } }
        Overlay.JoinInvite -> if (state.account != null) JoinInviteDialog(state.busy, viewModel, joined = joinedSpace) { overlay = null }
        // Keyed by the opening, so another link starts over even while this one is shown.
        is Overlay.OpenedInviteLink -> if (state.account != null) key(shown.request.id) {
            JoinInviteDialog(state.busy, viewModel, shown.request, joinedSpace) { overlay = null }
        }
        is Overlay.Invitation -> InvitationDialog(shown.space, state.busy, state.error, { overlay = null },
            { viewModel.acceptInvitation(shown.space, joinedSpace) },
            { viewModel.declineInvitation(shown.space) { overlay = null } })
        Overlay.ManageSpace -> state.selectedSpace?.let { detail -> ManageSpaceDialog(state, detail, viewModel, { overlay = null }) }
        is Overlay.InvitePeople -> state.selectedSpace?.takeIf { state.spaceBits.holds(Permission.CREATE_INVITES) }?.let { detail ->
            key(detail.space.id, shown.initialChannelId) {
                InvitePeopleDialog(state, detail, viewModel, shown.initialChannelId, { overlay = null })
            }
        }
        is Overlay.CreateChannel -> state.selectedSpace?.let { detail -> CreateChannelDialog(detail, shown.category, state.busy, state.error, viewModel::clearError, { overlay = null }) { name, private, category ->
            // Web opens a new private channel's settings so people can be added.
            viewModel.createChannel(name, private, category) { created -> overlay = if (created.private) Overlay.ManageChannel(created) else null }
        } }
        is Overlay.EditCategory -> state.selectedSpace?.takeIf { state.spaceBits.holds(Permission.MANAGE_CHANNELS) }?.let { detail ->
            key(detail.space.id, shown.category?.id) { CategoryDialog(state, shown.category, viewModel) { overlay = null } }
        }
        Overlay.StartDirect -> StartDirectDialog(state, state.busy, directCandidates(state.people, state.account?.id ?: state.chatAuthorId), viewModel::refreshPeople, { overlay = null }, viewModel::lookupDirectPerson,
            { existing -> overlay = null; viewModel.selectDirect(existing) },
            { usernames, separate, failed -> viewModel.startGroup(usernames, separate, done = { overlay = null }, failed = failed) }) { username, failed ->
            viewModel.startDirect(username, done = { overlay = null }, failed = failed)
        }
        // Closes by itself once the group leaves the list (you left it, or lost access).
        is Overlay.GroupSettings -> state.directConversations.firstOrNull { it.id == shown.id && it.group != null }?.let { conversation ->
            key(conversation.id) { GroupSettingsDialog(state, conversation, viewModel, { overlay = null }) { overlay = Overlay.LeaveGroup(conversation.id) } }
        } ?: LaunchedEffect(Unit) { overlay = null }
        is Overlay.LeaveGroup -> state.directConversations.firstOrNull { it.id == shown.id && it.group != null }?.let { conversation ->
            key(conversation.id) { LeaveGroupDialog(conversation, viewModel) { overlay = null } }
        } ?: LaunchedEffect(Unit) { overlay = null }
        is Overlay.ManageChannel -> ManageChannelDialog(state, state.selectedSpace?.channels?.find { it.id == shown.channel.id } ?: shown.channel, viewModel) { overlay = null }
        is Overlay.LeaveChannel -> {
            // Administrators (the owner included) see every private channel.
            val keepsAccess = state.spaceBits.holds(Permission.ADMINISTRATOR)
            val privateLoss = shown.channel.private && !keepsAccess
            val consequence = when {
                privateLoss -> "You’ll lose access and need another invitation to return."
                keepsAccess && shown.channel.private -> "It will leave your sidebar. You keep access and can rejoin from Browse channels."
                else -> "It will leave your sidebar. You can still preview it and rejoin from Browse channels."
            }
            ConfirmDialog("Leave #${shown.channel.name}?", "$consequence If you’re in its voice call, you’ll disconnect.", "Leave channel", state.busy, { overlay = null }, pendingLabel = "Leaving…", focusCancel = true) {
                viewModel.leaveChannel(shown.channel); overlay = null
            }
        }
        // Closing without answering asks again next launch.
        Overlay.OfficialOffer -> state.officialOffer?.let { offer -> OfficialSpaceOfferDialog(offer, viewModel) { viewModel.closeOfficialOffer(); overlay = null } }
        Overlay.LeaveSpace -> ConfirmDialog("Leave ${state.selectedSpace?.space?.name}?", "You will lose access to its channels and conversations. An owner can add you again later.", "Leave space", state.busy, { overlay = null }, pendingLabel = "Leaving…", error = state.error, focusCancel = true) { viewModel.leaveCurrentSpace { overlay = null } }
        // From Settings, closing returns to Settings; from the account bar, to the composer.
        Overlay.Profile -> ProfileEditor(state, viewModel) { overlay = null; if (settingsPage == null) viewModel.returnFocusToComposer(null) }
        Overlay.Settings -> LaunchedEffect(Unit) { overlay = null; settingsPage = SettingsPage.Root }
        is Overlay.WhatsNew -> {
            DisposableEffect(shown.snapshot) { onDispose { viewModel.whatsNew.dismiss(shown.snapshot?.sequence) } }
            WhatsNewDialog(whatsNew, shown.snapshot, shown.automatic, viewModel::refreshWhatsNew) {
                viewModel.whatsNew.dismiss(shown.snapshot?.sequence)
                overlay = null
            }
        }
        is Overlay.AudioPanelOverlay -> when (shown.panel) {
            AudioPanel.Test -> AudioTestDialog(voice) { overlay = null }
            AudioPanel.Connection -> ConnectionDetailsDialog(voice) { overlay = null }
            AudioPanel.Diagnostics -> AudioDiagnosticsDialog { overlay = null }
        }
        null -> Unit
    }
}

@Composable private fun BrandLoading(onReportSquishes: (Int, Int) -> Unit = { _, _ -> }) = Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Wordmark()
        SquishyCaperLoader(onReportSquishes = onReportSquishes)
    }
}

internal val LocalBrandAvatar = compositionLocalOf { 0 }
/** The account bar's Settings button ("User Settings"), which takes focus back when Settings closes. */
private val LocalSettingsFocus = staticCompositionLocalOf<FocusRequester?> { null }

/** The wordmark. With [openClicker], its mascot dot opens the Caper Clicker, as on web. */
@Composable private fun Wordmark(modifier: Modifier = Modifier, openClicker: (() -> Unit)? = null) = Box(modifier.size(width = 132.dp, height = 35.dp)) {
    Image(painterResource(R.drawable.caper_wordmark), null, Modifier.fillMaxSize().clearAndSetSemantics { contentDescription = "Caper" })
    if (openClicker != null) {
        val context = LocalContext.current
        // The dot spans x 114.5–131.2 and y 11.5–28.2 of the 132 × 35 wordmark (web's .wordmark-character);
        // an invisible 30 dp target is centred on it.
        Box(
            Modifier.offset(x = 107.9.dp, y = 4.9.dp).size(30.dp).clip(CircleShape)
                .clickable(role = Role.Button) {
                    CaperClickerEngine.setEasterEggUnlocked(context, true)
                    openClicker()
                }
                .semantics { contentDescription = "Caper Clicker" },
        )
    }
}

@Composable private fun HomeScreen(
    state: AppUiState,
    voice: VoiceState,
    navigationOpen: Boolean,
    setNavigationOpen: (Boolean) -> Unit,
    show: (Overlay) -> Unit,
    viewModel: CaperViewModel,
) {
    var channelsExpanded by rememberSaveable { mutableStateOf(true) }
    val view = LocalView.current
    // Browse channels (every channel, with search) or only joined ones; the empty state can open it too.
    var browsing by remember(state.selectedSpace?.space?.id) { mutableStateOf(false) }
    val conversationState = rememberSaveableStateHolder()
    // Outside per-conversation saved state and transient thread panels: picker results
    // return to their original channel/thread, including after navigation or resizing.
    var pickingChannel by rememberSaveable { mutableStateOf<String?>(null) }
    var pickingThread by rememberSaveable { mutableStateOf<String?>(null) }
    var pickingEpoch by rememberSaveable { mutableLongStateOf(0L) }
    fun picked(uris: List<android.net.Uri>) {
        pickingChannel?.let { viewModel.addAttachments(uris, AttachmentDraftTarget(it, pickingThread), pickingEpoch) }
        pickingChannel = null; pickingThread = null
    }
    val media = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(AttachmentPolicy.MAX_ATTACHMENTS), ::picked)
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::picked)
    fun pickFiles(target: AttachmentDraftTarget, photos: Boolean) {
        pickingChannel = target.channelId; pickingThread = target.threadRootId; pickingEpoch = viewModel.accountEpoch
        runCatching {
            if (photos) media.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            else documents.launch(arrayOf("*/*"))
        }.onFailure { pickingChannel = null; pickingThread = null }
    }
    val context = LocalContext.current
    val latestState by rememberUpdatedState(state)
    var pendingVoiceJoin by remember(viewModel.accountEpoch, viewModel.spaceAccessEpoch, state.selectedSpace?.space?.id) { mutableStateOf<VoiceJoinIntent?>(null) }
    var voicePermissionError by remember { mutableStateOf<String?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { grants ->
        val requested = pendingVoiceJoin
        if (requested?.isCurrent(latestState, viewModel.accountEpoch) == true &&
            VoiceCallService.joinAuthorizationCurrent(requested.controlEpoch)) {
            if (grants[Manifest.permission.RECORD_AUDIO] == true) {
                voicePermissionError = null
                viewModel.authorizeVoiceJoin(requested, {
                    // Without Speak there, the call starts muted.
                    VoiceCallService.setSpeakAllowed(context, latestState.channelAllowsIn(requested.spaceId, requested.channelId, Permission.SPEAK) ?: true)
                    VoiceCallService.start(context, requested.channelId, requested.spaceId, requested.channelName,
                        requested.spaceName, requested.displayName, requested.demo, requested.controlEpoch,
                        requested.joinStartedAt, latestState.voiceSessionStartedAt[if (requested.demo) "" else requested.channelId])
                    if (pendingVoiceJoin == requested) pendingVoiceJoin = null
                }, {
                    if (pendingVoiceJoin == requested) pendingVoiceJoin = null
                    voicePermissionError = it
                })
            } else {
                pendingVoiceJoin = null
                voicePermissionError = "Microphone permission is required to join voice. Allow microphone access in Android app settings or try Join again."
            }
        } else pendingVoiceJoin = null
    }
    // Speak follows the call's channel bits; a revoke mutes at once. Unknown bits (another space open) keep the last answer.
    val callSpeak = voice.channelId?.let { state.channelAllowsIn(voice.spaceId, it, Permission.SPEAK) }
    LaunchedEffect(callSpeak) { if (callSpeak != null) VoiceCallService.setSpeakAllowed(context, callSpeak) }
    // Sharing follows Stream the same way; the call's state forgets it between calls, so it is set again.
    val callStream = voice.channelId?.let { state.channelAllowsIn(voice.spaceId, it, Permission.STREAM) }
    LaunchedEffect(callStream, voice.streamAllowed) { if (callStream != null && callStream != voice.streamAllowed) VoiceCallService.setStreamAllowed(callStream) }
    // Push is on by default: on Android 13+ opening the app asks once per account.
    var pushPromptEpoch by remember { mutableLongStateOf(-1L) }
    val pushPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        viewModel.pushPromptAnswered(granted, pushPromptEpoch)
    }
    LaunchedEffect(state.pushPrompt) {
        if (state.pushPrompt && Build.VERSION.SDK_INT >= 33) {
            pushPromptEpoch = viewModel.accountEpoch
            viewModel.pushPromptShown()
            pushPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
    if (pendingVoiceJoin != null) {
        LaunchedEffect(voice, pendingVoiceJoin, state) {
            val requested = pendingVoiceJoin ?: return@LaunchedEffect
            if (!requested.isCurrent(state, viewModel.accountEpoch) || !VoiceCallService.joinAuthorizationCurrent(requested.controlEpoch)) pendingVoiceJoin = null
        }
    }
    val joinVoiceNow: (Channel) -> Unit = joinVoiceNow@{ channel ->
        // A DM's call: any DM you can call, open or not (Accept may come before it opens). The
        // authorization asks the server whether its call is available, so an unchecked status may try.
        if (channel.direct) {
            val direct = state.directConversations.firstOrNull { it.id == channel.id }?.takeIf { it.callable(state.account?.id, state.blockedIds) }
                ?: return@joinVoiceNow
            if (pendingVoiceJoin == null && voice.phase != VoiceState.Phase.CONNECTING && voice.phase != VoiceState.Phase.RECONNECTING &&
                BuildConfig.ENABLE_NATIVE_VOICE && state.voiceAvailable(channel) != false && channel.id !in state.deniedVoiceChannels &&
                !(inVoice(voice) && voice.channelId == channel.id)) {
                Haptics.toggle(view, on = true)
                voicePermissionError = null
                pendingVoiceJoin = VoiceJoinIntent(channel.id, null, direct.title, "",
                    state.account?.displayName ?: "Guest", state.account?.id, viewModel.accountEpoch, false,
                    VoiceCallService.beginJoinAuthorization())
                permission.launch(buildList {
                    add(Manifest.permission.RECORD_AUDIO)
                    if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
                }.toTypedArray())
            }
            return@joinVoiceNow
        }
        // The open space's joined channel, or a visited space channel (feedback team).
        val visited = state.visit?.takeIf { !it.direct && it.channelId == channel.id }
        val space = state.selectedSpace?.space
        val spaceId = if (visited != null) visited.spaceId else space?.id
        val spaceName = if (visited != null) visited.spaceName.orEmpty() else space?.name
        val demo = visited == null && space?.demo == true
        val allowed = visited != null || channel.joined && state.selectedSpace?.channels?.any { it.id == channel.id && it.joined } == true &&
            state.channelAllowsIn(spaceId, channel.id, Permission.CONNECT) != false
        if (pendingVoiceJoin == null && voice.phase != VoiceState.Phase.CONNECTING && voice.phase != VoiceState.Phase.RECONNECTING &&
            BuildConfig.ENABLE_NATIVE_VOICE && spaceId != null && spaceName != null && state.voiceAvailable(channel) == true &&
            allowed && channel.id !in state.deniedVoiceChannels) {
            Haptics.toggle(view, on = true)
            voicePermissionError = null
            pendingVoiceJoin = VoiceJoinIntent(channel.id, spaceId, channel.name, spaceName,
                state.account?.displayName ?: "Guest", state.account?.id, viewModel.accountEpoch, demo,
                VoiceCallService.beginJoinAuthorization())
            permission.launch(buildList {
                add(Manifest.permission.RECORD_AUDIO)
                if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            }.toTypedArray())
        }
    }
    // Your call card's Leave, or Cancel while joining.
    val leaveVoiceNow: () -> Unit = {
        Haptics.toggle(view, on = false)
        VoiceCallService.stop(context)
    }
    // Stable callbacks that run the latest logic, so channel rows skip while other state changes.
    val latestJoinVoice by rememberUpdatedState(joinVoiceNow)
    val latestLeaveVoice by rememberUpdatedState(leaveVoiceNow)
    val joinVoice: (Channel) -> Unit = remember { { channel -> latestJoinVoice(channel) } }
    val leaveVoice: () -> Unit = remember { { latestLeaveVoice() } }
    // Accept (in the app or on a notification): join that DM's call once it is listed.
    LaunchedEffect(state.callJoinRequest, state.directConversations, state.screen) {
        val id = state.callJoinRequest ?: return@LaunchedEffect
        if (state.screen != SessionScreen.Home) return@LaunchedEffect
        val direct = state.directConversations.firstOrNull { it.id == id } ?: return@LaunchedEffect
        viewModel.consumeCallJoinRequest(id)
        if (!direct.callable(state.account?.id, state.blockedIds)) voicePermissionError = "You can’t call in this conversation."
        else joinVoice(Channel(id, "", direct.title, private = true, direct = true))
    }
    Column(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val narrow = maxWidth <= 760.dp
            LaunchedEffect(narrow, navigationOpen) { viewModel.setConversationVisible(!narrow || !navigationOpen) }
            // 60 rail + 280 channels + 320 minimum chat + 220 members.
            val medium = maxWidth < 880.dp
            var membersVisible by remember { mutableStateOf(!narrow) }
            LaunchedEffect(narrow) { if (narrow) membersVisible = false }
            // A thread takes the member column's place: opening one hides the member list, and
            // closing it brings the list back unless the reader showed or hid it meanwhile.
            var membersHiddenForThread by remember { mutableStateOf(false) }
            val threadOpen = state.thread != null
            LaunchedEffect(threadOpen) {
                if (threadOpen && !narrow && membersVisible) { membersHiddenForThread = true; membersVisible = false }
                else if (!threadOpen && membersHiddenForThread) { membersHiddenForThread = false; if (!narrow) membersVisible = true }
            }
            // While the thread hid it, the list can only be shown again, which makes it the reader's choice.
            LaunchedEffect(membersVisible) { if (membersVisible) membersHiddenForThread = false }
            // The member list only shows in a joined channel; elsewhere Back must reach the system.
            val membersShown = membersVisible && state.selectedChannel?.joined == true && state.selectedDirectId == null && state.visit == null
            SideEffect { viewModel.composerCovered = narrow && (navigationOpen || membersShown) }
            BackHandler(enabled = narrow && (membersShown || navigationOpen)) {
                if (membersShown && !navigationOpen) membersVisible = false else setNavigationOpen(false)
            }
            // Web's empty state "Browse channels": the sidebar lists every channel, in the drawer on phones.
            val browseChannels: () -> Unit = { browsing = true; channelsExpanded = true; if (narrow) setNavigationOpen(true) }
            Surface(
                Modifier.fillMaxSize(),
                color = Surface,
            ) {
                if (narrow) {
                    val drawer = rememberSlideDrawer(navigationOpen)
                    val latestSetNavigationOpen by rememberUpdatedState(setNavigationOpen)
                    LaunchedEffect(navigationOpen) { if (!drawer.dragging) drawer.settle(navigationOpen) }
                    // Browse is composed only while it shows or the conversation moves.
                    val browseUncovered by remember { derivedStateOf { drawer.value > 0f } }
                    // The member list slides over the conversation the same way, from the trailing edge.
                    val members = rememberSlideDrawer(membersShown)
                    // Browse and the member list cover the composer: its focus and keyboard go with it.
                    val focusManager = LocalFocusManager.current
                    LaunchedEffect(navigationOpen, membersShown) { if (navigationOpen || membersShown) focusManager.clearFocus() }
                    LaunchedEffect(membersShown) { if (!members.dragging) members.settle(membersShown) }
                    val membersInView by remember { derivedStateOf { members.value > 0f } }
                    val inDirect = state.selectedDirectId != null
                    val navSpaceId = if (inDirect) null else (state.openingSpaceId ?: state.selectedSpace?.space?.id)
                    val navRowKey = if (inDirect) "dm:${state.selectedDirectId}" else state.selectedChannel?.id?.let { "ch:$it" }
                    val activeDirectAsset = state.selectedDirectId?.let { dmId ->
                        val dm = state.directConversations.firstOrNull { it.id == dmId }
                        when {
                            dm == null -> null
                            dm.isSelf(state.account?.id) -> state.account?.avatarAsset
                            else -> dm.peer?.avatarAsset ?: dm.group?.others(state.account?.id)?.firstOrNull()?.avatarAsset
                        }
                    }
                    val navGlow = rememberNavGlowHostState(
                        spaces = state.spaces,
                        selectedSpaceId = navSpaceId,
                        activeRowKey = navRowKey,
                        inDirect = inDirect,
                        activeDirectAsset = activeDirectAsset,
                        covered = !navigationOpen,
                    )
                    CompositionLocalProvider(LocalBrowseDrawer provides drawer, LocalMembersDrawer provides members, LocalNavGlow provides navGlow) {
                        Box(Modifier.fillMaxSize().clipToBounds().background(Blackout).browseDrag(drawer) { latestSetNavigationOpen(it) }) {
                            // Browse, account bar included, stays still beneath the conversation, which slides off to reveal it.
                            if (navigationOpen || browseUncovered) Column(Modifier.fillMaxHeight().fillMaxWidth(BROWSE_SHARE).then(if (navigationOpen) Modifier else Modifier.clearAndSetSemantics {})) {
                                Row(Modifier.weight(1f).onGloballyPositioned { navGlow.rootBounds = it.boundsInRoot() }.browseSwipeRegion(drawer, enabled = state.selectedChannel != null || state.selectedDirectId != null || state.feedbackShown)) {
                                    SpaceRail(state, voice, viewModel, show, browseChannels, Modifier.width(60.dp), closeNavigation = { setNavigationOpen(false) })
                                    ChannelSidebar(state, voice, viewModel, show,
                                        Modifier.weight(1f).padding(top = 8.dp, end = 8.dp).clip(RoundedCornerShape(RadiusCanvas)),
                                        channelsExpanded, { channelsExpanded = it }, browsing, { browsing = it }, pendingVoiceJoin, voicePermissionError,
                                        { voicePermissionError = null }, joinVoice, leaveVoice, showAccountBar = false) { setNavigationOpen(false) }
                                }
                                // The full width, below the rail too.
                                AccountBar(state, voice, viewModel, show, leaveVoice = leaveVoice, narrow = true) { setNavigationOpen(false) }
                            }
                            Box(Modifier.fillMaxSize().conversationLayer(drawer).background(Surface)
                                .browseDrag(members, direction = -1f,
                                    // Known before the panel is first composed, so the first swipe follows the finger too.
                                    travel = { width -> membersTravel(width, MEMBERS_MAX_WIDTH.toPx(), MEMBERS_END.toPx(), MEMBERS_MARGIN.toPx()) }) { membersVisible = it }
                                .then(if (navigationOpen) Modifier.clearAndSetSemantics {} else Modifier)) {
                                conversationState.SaveableStateProvider(state.selectedChannel?.id ?: if (state.feedbackShown) "feedback" else "empty") {
                                    CompositionLocalProvider(
                                        LocalSpaceGlowPaused provides (LocalSpaceGlowPaused.current || navigationOpen || membersShown),
                                    ) {
                                        Conversation(state, voice, viewModel, show, true, membersVisible, { membersVisible = !membersVisible }, voicePermissionError,
                                            { voicePermissionError = null }, joinVoice, pendingVoiceJoin, ::pickFiles, browseChannels) { setNavigationOpen(true) }
                                    }
                                }
                                // Composed while shown or sliding; it moves with the conversation over Browse.
                                if (membersShown || membersInView) {
                                    Box(Modifier.fillMaxSize().padding(top = 54.dp).graphicsLayer { alpha = members.value }
                                        .background(Color.Black.copy(alpha = 0.25f))
                                        .browseSwipeRegion(members, enabled = membersShown)
                                        .then(if (membersShown) Modifier.clickable(
                                            interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() },
                                            indication = null,
                                        ) { membersVisible = false } else Modifier))
                                    MemberPresencePanel(state, viewModel,
                                        Modifier.padding(top = 62.dp, end = MEMBERS_END, bottom = 8.dp).widthIn(max = MEMBERS_MAX_WIDTH).fillMaxHeight().align(Alignment.CenterEnd)
                                            .membersLayer(members)
                                            .border(1.dp, Border, RoundedCornerShape(RadiusCanvas))
                                            .browseSwipeRegion(members, enabled = membersShown)
                                            .pointerInput(Unit) { detectTapGestures {} }
                                            .then(if (membersShown) Modifier else Modifier.clearAndSetSemantics {}),
                                        close = { membersVisible = false })
                                }
                                // Over the conversation peeking beside Browse: a tap returns to it, and a swipe left starts here too.
                                if (navigationOpen) Box(Modifier.fillMaxSize().browseSwipeRegion(drawer, enabled = true)
                                    .clickable(
                                        interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() },
                                        indication = null,
                                    ) { setNavigationOpen(false) })
                            }
                        }
                    }
                } else {
                    val inDirect = state.selectedDirectId != null
                    val navSpaceId = if (inDirect) null else (state.openingSpaceId ?: state.selectedSpace?.space?.id)
                    val navRowKey = if (inDirect) "dm:${state.selectedDirectId}" else state.selectedChannel?.id?.let { "ch:$it" }
                    val activeDirectAsset = state.selectedDirectId?.let { dmId ->
                        val dm = state.directConversations.firstOrNull { it.id == dmId }
                        when {
                            dm == null -> null
                            dm.isSelf(state.account?.id) -> state.account?.avatarAsset
                            else -> dm.peer?.avatarAsset ?: dm.group?.others(state.account?.id)?.firstOrNull()?.avatarAsset
                        }
                    }
                    val navGlow = rememberNavGlowHostState(
                        spaces = state.spaces,
                        selectedSpaceId = navSpaceId,
                        activeRowKey = navRowKey,
                        inDirect = inDirect,
                        activeDirectAsset = activeDirectAsset,
                    )
                    CompositionLocalProvider(LocalNavGlow provides navGlow) {
                        Row {
                            Row(Modifier.onGloballyPositioned { navGlow.rootBounds = it.boundsInRoot() }) {
                                SpaceRail(state, voice, viewModel, show, browseChannels, Modifier.width(60.dp))
                                ChannelSidebar(state, voice, viewModel, show, Modifier.width(280.dp), channelsExpanded, { channelsExpanded = it }, browsing, { browsing = it }, pendingVoiceJoin, voicePermissionError, { voicePermissionError = null },
                                    joinVoice, leaveVoice)
                            }
                            if (medium) Box(Modifier.weight(1f).fillMaxHeight()) {
                                Conversation(state, voice, viewModel, show, false, membersVisible, { membersVisible = !membersVisible }, voicePermissionError,
                                    { voicePermissionError = null }, joinVoice, pendingVoiceJoin, ::pickFiles, browseChannels, Modifier.fillMaxSize()) { setNavigationOpen(true) }
                                if (membersVisible && state.selectedChannel?.joined == true && state.selectedDirectId == null && state.visit == null) MemberPresencePanel(state, viewModel, Modifier.padding(top = 54.dp).width(220.dp).fillMaxHeight().align(Alignment.CenterEnd), close = { membersVisible = false })
                            } else {
                                Conversation(state, voice, viewModel, show, false, membersVisible, { membersVisible = !membersVisible }, voicePermissionError,
                                    { voicePermissionError = null }, joinVoice, pendingVoiceJoin, ::pickFiles, browseChannels, Modifier.weight(1f)) { setNavigationOpen(true) }
                                if (membersVisible && state.selectedChannel?.joined == true && state.selectedDirectId == null && state.visit == null) MemberPresencePanel(state, viewModel, Modifier.width(220.dp).fillMaxHeight(), close = { membersVisible = false })
                            }
                        }
                    }
                }
            }
            // A DM call ringing you, over whatever is open; never for a call you are in.
            state.incomingCall?.takeIf { !(inVoice(voice) && voice.channelId == it.conversationId) }?.let { call ->
                key(call.notificationId) {
                    // The caller's current picture when you share a DM with them; otherwise their built-in avatar.
                    val caller = state.directConversations.firstNotNullOfOrNull { direct -> direct.people.firstOrNull { it.id == call.senderId } }
                    IncomingCallCard(call, caller?.avatarAsset, caller?.avatarUrl, accept = viewModel::acceptIncomingCall, decline = viewModel::declineIncomingCall,
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = 8.dp, start = 12.dp, end = 12.dp).widthIn(max = 420.dp))
                }
            }
        }
    }
}

/** Web's Send icon button: a soft chalk glow once there is something to send,
 *  not a solid fill; disabled, it steps back to neutral chrome. While the composer has nothing to
 *  send ([visible] false) it is gone, not disabled: no space, focus or announcement, so the field
 *  widens. It fades and scales up into place each time it returns; hiding is instant. */
@Composable internal fun ComposerSendButton(
    onClick: () -> Unit,
    modifier: Modifier,
    enabled: Boolean,
    visible: Boolean,
    onLongClick: (() -> Unit)? = null,
    editing: Boolean = false,
) {
    if (!visible) return
    val shown = Modifier.entrance(MOTION_FAST, scale = 0.85f).then(modifier)
    val label = when {
        editing -> "Save changes"
        onLongClick != null -> "Send (hold to schedule)"
        else -> "Send"
    }
    LabelTooltip(label) {
        val interactions = remember { MutableInteractionSource() }
        val bg = if (enabled) Action else SurfaceRaised
        val fg = if (enabled) OnAction else TextMuted
        Box(
            shown
                .clip(CircleShape)
                .background(bg, CircleShape)
                .combinedClickable(
                    enabled = enabled,
                    role = Role.Button,
                    interactionSource = interactions,
                    indication = null,
                    onLongClickLabel = if (!editing && onLongClick != null) "Schedule message" else null,
                    onLongClick = if (editing) null else onLongClick,
                    onClick = onClick,
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (editing) {
                Icon(
                    painterResource(R.drawable.lucide_check),
                    null,
                    Modifier.size(17.dp),
                    tint = fg,
                )
            } else {
                // The paper plane's weight sits up and right of its box: nudge it to look centred.
                Icon(
                    painterResource(R.drawable.lucide_send),
                    null,
                    Modifier.offset(x = (-1).dp, y = 1.dp).size(17.dp).iconMotion(IconMotion.Send, interactions),
                    tint = fg,
                )
            }
        }
    }
}

/** A space tile lifted in the rail: its place and every tile's centre when it lifted, and where it is now. */
private class RailDrag(val id: String, val index: Int, val tops: List<Float>, val ids: List<String>) {
    var delta by mutableFloatStateOf(0f)
    var target by mutableIntStateOf(index)
}

@Composable private fun SpaceRail(
    state: AppUiState,
    voice: VoiceState,
    viewModel: CaperViewModel,
    show: (Overlay) -> Unit,
    browseChannels: () -> Unit,
    modifier: Modifier = Modifier,
    closeNavigation: (() -> Unit)? = null,
) {
    val now = rememberMuteClock(state.notificationSettings)
    // Press and hold a tile: the space name's menu, beside the tile. Browse and
    // the dialogs open its space first, then run once it is selected.
    var menuSpaceId by remember { mutableStateOf<String?>(null) }
    var menuPage by remember { mutableStateOf(NotificationMenuPage.Main) }
    val closeMenu = { menuSpaceId = null; menuPage = NotificationMenuPage.Main }
    var afterOpen by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    val browse by rememberUpdatedState(browseChannels)
    val currentSpaceId = state.selectedSpace?.space?.id
    val railSpaceId = state.openingSpaceId ?: currentSpaceId
    LaunchedEffect(currentSpaceId, afterOpen) {
        val (id, action) = afterOpen ?: return@LaunchedEffect
        if (id == currentSpaceId) { afterOpen = null; action() }
    }
    fun openThen(spaceId: String, action: () -> Unit) {
        closeMenu()
        if (spaceId == currentSpaceId) action() else { afterOpen = spaceId to action; viewModel.selectSpace(spaceId) }
    }
    val context = LocalContext.current
    val glowScope = rememberCoroutineScope()
    // Each space tile's centre y in the rail's scrolled content: the selected space's glow flows between them.
    val tileCentres = remember { mutableStateMapOf<String, Float>() }
    val scroll = rememberScrollState()
    val haptics = LocalHapticFeedback.current
    val still = reducedMotion()
    // A dropped order shows at once, before the view model's list reaches this composition.
    var localOrder by remember { mutableStateOf<List<String>?>(null) }
    LaunchedEffect(state.spaces) { localOrder = null }
    val spaces = remember(state.spaces, localOrder) {
        localOrder?.let { order ->
            val byId = state.spaces.associateBy { it.id }
            order.mapNotNull(byId::get) + state.spaces.filter { it.id !in order }
        } ?: state.spaces
    }
    val latestSpaces by rememberUpdatedState(spaces)
    fun reorder(ids: List<String>) { localOrder = ids; viewModel.orderSpaces(ids) }
    fun openMenu(spaceId: String) { menuSpaceId = spaceId; viewModel.refreshNotificationSettings() }
    // Press and hold, then drag: the tile follows the finger and the others step aside (web's SpaceRail).
    var drag by remember { mutableStateOf<RailDrag?>(null) }
    // After a drop, the dragged tile glides from under the finger into its slot.
    val settle = remember { Animatable(0f) }
    var settleId by remember { mutableStateOf<String?>(null) }
    val reorderable = state.account != null
    val navGlow = LocalNavGlow.current
    SideEffect { navGlow?.hasRailFooter = state.account != null }
    Column(modifier.fillMaxHeight().background(Blackout).navGlowRail(navGlow), horizontalAlignment = Alignment.CenterHorizontally) {
      Box(Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { coords ->
          if (navGlow != null) navGlow.railViewportBottomInRoot = coords.boundsInRoot().bottom
      }) {
        Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(top = 13.dp, bottom = 14.dp)
        .pointerInput(reorderable, still) {
            if (!reorderable) return@pointerInput
            val half = 24.dp.toPx()
            awaitEachGesture {
                // The Initial pass sees the press before the tile's click and the rail's scroll.
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val mouse = down.type == PointerType.Mouse
                if (mouse && !currentEvent.buttons.isPrimaryPressed) return@awaitEachGesture
                val shown = latestSpaces
                val tops = shown.map { tileCentres[it.id] ?: return@awaitEachGesture }
                val index = tops.indexOfFirst { abs(it - down.position.y) <= half }
                if (index < 0 || shown[index].demo) return@awaitEachGesture
                val slop = if (mouse) 5.dp.toPx() else viewConfiguration.touchSlop
                fun lift() = RailDrag(shown[index].id, index, tops, shown.map { it.id }).also { closeMenu(); drag = it }
                // Before the hold: a release is the tile's tap and movement is a scroll, but a mouse drags at once.
                var dragging: RailDrag? = null
                // null: held still until the long-press timeout; false: released or scrolled; true: a mouse drag.
                val early: Boolean? = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                    var outcome: Boolean? = null
                    while (outcome == null) {
                        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                        outcome = when {
                            change == null || !change.pressed -> false
                            mouse && abs(change.position.y - down.position.y) > slop -> { dragging = lift(); true }
                            !mouse && (change.position - down.position).getDistance() > slop -> false
                            else -> null
                        }
                    }
                    outcome
                }
                if (early == false) return@awaitEachGesture
                // Held still: the space's menu, as before; moving on from here drags instead.
                if (dragging == null) { haptics.performHapticFeedback(HapticFeedbackType.LongPress); openMenu(shown[index].id) }
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                    // The release ends the hold or drag; it must not also open the space.
                    change.consume()
                    if (!change.pressed) break
                    if (dragging == null && abs(change.position.y - down.position.y) > slop) dragging = lift()
                    val current = dragging ?: continue
                    // Near an edge, a long rail scrolls toward the finger.
                    val inView = change.position.y - scroll.value + 13.dp.toPx()
                    if (inView < 32.dp.toPx()) scroll.dispatchRawDelta(-8.dp.toPx())
                    else if (inView > scroll.viewportSize - 32.dp.toPx()) scroll.dispatchRawDelta(8.dp.toPx())
                    val delta = (change.position.y - down.position.y).coerceIn(tops.first() - tops[index], tops.last() - tops[index])
                    current.delta = delta
                    val target = tops.indices.minBy { abs(tops[it] - tops[index] - delta) }
                    if (target != current.target) current.target = target
                }
                val dropped = dragging ?: return@awaitEachGesture
                settleId = dropped.id
                val from = tops[index] + dropped.delta - tops[dropped.target]
                glowScope.launch(start = CoroutineStart.UNDISPATCHED) {
                    settle.snapTo(if (still) 0f else from)
                    settle.animateTo(0f, tween(MOTION_BASE, easing = EaseOut))
                }
                drag = null
                if (dropped.target != index) reorder(dropped.ids.toMutableList().apply { add(dropped.target, removeAt(index)) })
            }
        },
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val unreadBySpace = remember(state.unreadSpaces) { state.unreadSpaces.associateBy { it.id } }
        spaces.forEachIndexed { index, space -> key(space.id) {
            val selected = railSpaceId == space.id
            val dragged = drag?.id == space.id
            // While another tile is dragged: how far this one steps aside, into the dragged tile's old place.
            val stepAside = drag?.let { current ->
                val at = current.ids.indexOf(space.id)
                when {
                    at < 0 || dragged -> 0f
                    at > current.index && at <= current.target -> current.tops[at - 1] - current.tops[at]
                    at >= current.target && at < current.index -> current.tops[at + 1] - current.tops[at]
                    else -> 0f
                }
            }
            val shift = remember { Animatable(0f) }
            LaunchedEffect(stepAside, still) {
                if (stepAside == null || still) shift.snapTo(stepAside ?: 0f) else shift.animateTo(stepAside, tween(MOTION_BASE, easing = EaseOut))
            }
            val movable = reorderable && !space.demo
            val above = spaces.getOrNull(index - 1)?.takeIf { movable && !it.demo }
            val below = spaces.getOrNull(index + 1)?.takeIf { movable && !it.demo }
            fun swap(other: Space) = reorder(spaces.map { when (it.id) { space.id -> other.id; other.id -> space.id; else -> it.id } })
            val muted = state.notificationSettings?.spaceMuted(space.id, now) == true
            val unreadEntry = unreadBySpace[space.id]
            val unread = unreadEntry != null
            // The dot means anything new; the count is only mentions and replies to you.
            val mentionCount = unreadEntry?.channels?.sumOf { it.mentionCount ?: 0 } ?: 0
            val mentionLabel = if (mentionCount > 0) "$mentionCount ${if (mentionCount == 1) "mention" else "mentions"}" else null
            val connected = state.account != null && voice.phase == VoiceState.Phase.CONNECTED && voice.spaceId == space.id
            val voiceActive = state.account != null && (connected || space.id in state.voiceActivitySpaceIds)
            val interaction = remember(space.id) { MutableInteractionSource() }
            val hovered by interaction.collectIsHoveredAsState()
            // The tile sits centred across the rail, as the glow behind it expects.
            // The offset comes before onPlaced, so the glow follows a dragged or stepping tile.
            Box(Modifier.zIndex(if (dragged || settleId == space.id) 1f else 0f).offset {
                val current = drag
                IntOffset(0, when {
                    current?.id == space.id -> current.delta
                    current != null -> shift.value
                    settleId == space.id -> settle.value
                    else -> 0f
                }.roundToInt())
            }.fillMaxWidth().onPlaced { tile ->
                val centre = tile.positionInParent().y + tile.size.height / 2f
                if (tileCentres[space.id] != centre) tileCentres[space.id] = centre
            }.onGloballyPositioned { tile ->
                // onPlaced misses the rail's scroll, which moves the tile without re-placing it.
                // Unclipped, so a tile partly under the footer still reports its true centre.
                val rootCenterY = tile.positionInRoot().y + tile.size.height / 2f
                if (navGlow != null && navGlow.spaceCentersInRoot[space.id] != rootCenterY) {
                    navGlow.spaceCentersInRoot[space.id] = rootCenterY
                }
            }, contentAlignment = Alignment.Center) {
                // New messages: a small dot in the rail margin, beside the tile. The
                // selected space's glow takes its place.
                val lifted = (hovered || dragged) && !selected
                val scale by animateFloatAsState(if (dragged) 1.06f else 1f, if (still) snap() else tween(MOTION_FAST, easing = EaseOut), label = "space lift")
                Box(Modifier.align(Alignment.CenterStart).width(6.dp), contentAlignment = Alignment.Center) {
                    if (!selected) androidx.compose.animation.AnimatedVisibility(unread, enter = fadeIn(tween(200)) + slideInHorizontally(tween(200)) { -it }, exit = ExitTransition.None) {
                        Box(Modifier.size(6.dp).background(Text, CircleShape))
                    }
                }
                Box(Modifier.graphicsLayer { scaleX = scale; scaleY = scale }) {
                    val shape = PictureShape
                    Surface(
                        Modifier.size(48.dp)
                            // Hover: a lift and brighter outline. The selected space shows the rail's glow instead.
                            .drawBehind {
                                if (lifted) drawRoundRect(Text.copy(alpha = 0.26f), topLeft = Offset(-0.5.dp.toPx(), -0.5.dp.toPx()), size = Size(size.width + 1.dp.toPx(), size.height + 1.dp.toPx()), cornerRadius = CornerRadius(14.9.dp.toPx()), style = Stroke(1.dp.toPx()))
                            }
                            .background(if (lifted) SurfaceRaised else Surface, shape)
                            // The rail's gesture handles press and hold (the menu) and dragging; this is the tap.
                            .alpha(if (muted) MUTED_ALPHA else 1f).clip(shape).hoverable(interaction).clickable(interactionSource = interaction, indication = null, role = Role.Button) { afterOpen = null; viewModel.selectSpace(space.id) }
                            .semantics {
                                contentDescription = if (space.official) "${space.name}, official" else space.name; if (selected) this.selected = true; stateDescription = listOfNotNull(if (unread) "Unread messages" else null, mentionLabel, if (muted) "Muted" else null, if (connected) "Connected to voice" else if (voiceActive) "Voice active" else null).joinToString(", ")
                                if (movable) {
                                    onLongClick("Space actions") { openMenu(space.id); true }
                                    customActions = listOfNotNull(
                                        above?.let { CustomAccessibilityAction("Move up") { swap(it); true } },
                                        below?.let { CustomAccessibilityAction("Move down") { swap(it); true } },
                                    )
                                }
                            },
                        color = if (lifted) SurfaceRaised else Surface, shape = shape,
                    ) {
                        SpaceTileFace(space.name, space.iconAsset, space.iconUrl, 48.dp, if (lifted) Text else TextMuted,
                            onPictureShown = { picture -> glowScope.launch { SpaceGlowColors.sample(context, picture) } })
                    }
                    // Out from the tile's side, tops aligned, rather than below it.
                    DropdownMenu(menuSpaceId == space.id, closeMenu, offset = DpOffset(56.dp, (-48).dp), containerColor = SurfaceRaised,
                        shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                        val owner = state.account?.id == space.ownerId
                        val railBits = space.bits(state.account?.id)
                        ScopeMenuContent(
                            menuPage, { menuPage = it }, "space", state.notificationSettings?.override(spaceKey(space.id)), state.notificationSettings?.inheritedLevel(),
                            { viewModel.setSpaceNotifications(space.id, it) }, closeMenu,
                            saving = spaceKey(space.id) in state.notificationSaving,
                            before = {
                                if (state.unreadSpaces.any { it.id == space.id && it.channels.isNotEmpty() }) {
                                    DropdownMenuItem(
                                        text = { Text("Mark as read") },
                                        onClick = { closeMenu(); viewModel.markSpaceRead(space.id) },
                                        leadingIcon = { MenuItemIcon(R.drawable.lucide_check) },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text("Browse channels") },
                                    onClick = { openThen(space.id) { browse() } },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_search) },
                                )
                            },
                            after = {
                                if (railBits.holds(Permission.CREATE_INVITES)) DropdownMenuItem({ Text("Invite people…") }, { openThen(space.id) { show(Overlay.InvitePeople()) } },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_user_plus) })
                                if (railBits and Permission.SETTINGS_ACCESS != 0L) DropdownMenuItem({ Text("Space settings") }, { openThen(space.id) { show(Overlay.ManageSpace) } },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_settings) })
                                // The owner can't leave their own space.
                                if (!owner) DropdownMenuItem({ Text("Leave space", color = ErrorText) }, { openThen(space.id) { show(Overlay.LeaveSpace) } },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_log_out, ErrorText) })
                            },
                        )
                    }
                    if (muted) Box(Modifier.align(Alignment.TopStart).offset(x = (-3).dp, y = (-3).dp).background(Blackout, CircleShape).padding(2.dp).clearAndSetSemantics {}) { MutedBell() }
                    // The official Caper space: a check on the tile's free corner (the tile's label says "official").
                    if (space.official) Box(Modifier.align(Alignment.BottomStart).offset(x = (-5).dp, y = 5.dp).size(20.dp).background(Blackout, CircleShape).padding(2.dp).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                        OfficialBadgeIcon()
                    }
                    if (voiceActive) Box(Modifier.align(Alignment.TopEnd).offset(x = 3.dp, y = (-3).dp).size(18.dp).background(if (connected) VoiceSessionGreen else Blackout, CircleShape).border(2.dp, Blackout, CircleShape).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                        Icon(painterResource(R.drawable.lucide_volume_2), null, Modifier.size(11.dp), tint = Text)
                    }
                    if (mentionCount > 0) Box(Modifier.align(Alignment.BottomEnd).offset(x = 3.dp, y = 3.dp).defaultMinSize(minWidth = 20.dp, minHeight = 20.dp).background(Terracotta, CircleShape).border(2.dp, Blackout, CircleShape).padding(horizontal = 5.dp, vertical = 2.dp).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                        Text(if (mentionCount > 99) "99+" else "$mentionCount", color = Text, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                    }
                }
            }
        } }
        state.invitations.forEach { invitation ->
            Surface(
                // The same 48dp tile (and touch target) as the spaces above it.
                Modifier.size(48.dp).clip(PictureShape).clickable(role = Role.Button) { show(Overlay.Invitation(invitation)) }.semantics {
                    contentDescription = "Invitation to ${invitation.name}"
                },
                color = Surface, shape = PictureShape, border = BorderStroke(1.dp, TerracottaBorder),
            ) { SpaceTileFace(invitation.name, invitation.iconAsset, invitation.iconUrl, 48.dp, TerracottaBright) }
        }
        val limits = state.limits
        val canCreateSpace = limits != null && state.spaces.count { it.ownerId == state.account?.id } < limits.ownedSpaces &&
            state.spaces.count { !it.demo } < limits.totalSpaces
        val spaceEnabled = state.account == null || canCreateSpace
        Surface(
            Modifier.size(48.dp).clip(PictureShape).clickable(enabled = spaceEnabled, role = Role.Button) { if (state.account == null) viewModel.showLogin() else show(Overlay.CreateSpace) }.semantics {
                contentDescription = "Create space"
                // Web's tooltip; Android has no hover, so it is the state description.
                if (!spaceEnabled) stateDescription = "Space limit reached (${limits?.ownedSpaces ?: 20} owned, ${limits?.totalSpaces ?: 100} total)"
            },
            color = Surface, shape = PictureShape, border = BorderStroke(1.dp, TerracottaBorder),
        ) { Box(contentAlignment = Alignment.Center) { Icon(painterResource(R.drawable.lucide_plus), null, tint = if (spaceEnabled) TerracottaBright else TerracottaBright.copy(alpha = 0.4f)) } }
        // Joining by link stays open at the owned-space limit; the server enforces the membership limit.
        if (state.account != null) Surface(
            Modifier.size(48.dp).clip(PictureShape).clickable(role = Role.Button) { show(Overlay.JoinInvite) }.semantics { contentDescription = "Join with invite link" },
            color = Surface, shape = PictureShape, border = BorderStroke(1.dp, Border),
        ) { Box(contentAlignment = Alignment.Center) { Icon(painterResource(R.drawable.lucide_link), null, Modifier.size(20.dp), tint = TextMuted) } }
        }
        if (state.account != null && scroll.canScrollForward) {
            Box(
                Modifier
                    .align(Alignment.BottomStart)
                    .fillMaxWidth()
                    .padding(end = 3.dp)
                    .height(12.dp)
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Blackout)))
            )
        }
      }
      if (state.account != null) {
        val dndLabel = rememberDndLabel(state.notificationSettings?.pausedUntil)
        val dndOn = dndLabel != null
        val inbox by viewModel.activityInbox.collectAsStateWithLifecycle()
        val unreadCount = inbox.unreadCount
        var activityOpen by remember { mutableStateOf(false) }
        HorizontalDivider(Modifier.padding(horizontal = 12.dp), color = BorderSubtle)
        Column(
            Modifier.fillMaxWidth().padding(vertical = 10.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val notifTooltip = when {
                dndOn -> "Notifications · Do Not Disturb ($dndLabel)"
                unreadCount > 0 -> "Notifications ($unreadCount unread)"
                else -> "Notifications"
            }
            Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
                LabelTooltip(notifTooltip) {
                    IconButton(
                        { activityOpen = true },
                        Modifier.size(44.dp).clip(ControlShape).background(Surface, ControlShape)
                            .border(1.dp, Border, ControlShape)
                            .semantics {
                                contentDescription = if (unreadCount > 0) "Notifications, $unreadCount unread" else "Notifications"
                                if (dndOn) stateDescription = "Do Not Disturb, $dndLabel"
                            },
                    ) {
                        Icon(
                            painterResource(if (dndOn) R.drawable.lucide_bell_off else R.drawable.lucide_bell),
                            null,
                            Modifier.size(19.dp),
                            tint = if (dndOn) TextMuted.copy(alpha = 0.65f) else TextMuted,
                        )
                    }
                }
                if (unreadCount > 0) Box(
                    Modifier.align(Alignment.TopEnd).offset(x = 3.dp, y = (-3).dp)
                        .defaultMinSize(minWidth = 18.dp, minHeight = 18.dp)
                        .background(if (dndOn) Border else Terracotta, CircleShape)
                        .border(2.dp, Blackout, CircleShape)
                        .padding(horizontal = 4.dp, vertical = 1.dp)
                        .clearAndSetSemantics {},
                    contentAlignment = Alignment.Center,
                ) {
                    Text(if (unreadCount > 99) "99+" else "$unreadCount", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, style = TabularNumbers)
                }
            }
            if (state.account.feedbackTeam) {
                val feedbackSelected = state.feedbackShown || state.visit != null
                val waiting = state.feedbackWaiting
                val feedbackTooltip = if (waiting > 0) "Feedback ($waiting waiting)" else "Feedback"
                Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
                    LabelTooltip(feedbackTooltip) {
                        IconButton(
                            { viewModel.openFeedbackInbox(); closeNavigation?.invoke() },
                            Modifier.size(44.dp).clip(ControlShape)
                                .background(if (feedbackSelected) TerracottaWash else Surface, ControlShape)
                                .border(1.dp, if (feedbackSelected) TerracottaBorder else Border, ControlShape)
                                .semantics {
                                    contentDescription = if (waiting > 0) "Feedback, $waiting ${if (waiting == 1) "conversation" else "conversations"} waiting for a reply" else "Feedback"
                                    if (feedbackSelected) selected = true
                                },
                        ) {
                            Icon(
                                painterResource(R.drawable.lucide_life_buoy),
                                null,
                                Modifier.size(19.dp),
                                tint = if (feedbackSelected) TerracottaBright else TextMuted,
                            )
                        }
                    }
                    if (waiting > 0) Box(
                        Modifier.align(Alignment.TopEnd).offset(x = 3.dp, y = (-3).dp)
                            .defaultMinSize(minWidth = 18.dp, minHeight = 18.dp)
                            .background(Terracotta, CircleShape)
                            .border(2.dp, Blackout, CircleShape)
                            .padding(horizontal = 4.dp, vertical = 1.dp)
                            .clearAndSetSemantics {},
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (waiting > 99) "99+" else "$waiting", color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, style = TabularNumbers)
                    }
                }
            }
        }
        ActivityInboxModal(shown = activityOpen, onDismiss = { activityOpen = false }, viewModel = viewModel, onOpened = { closeNavigation?.invoke() })
      }
    }
}

/**
 * One channel in the sidebar. Its inputs are the values it shows, so a row skips
 * when other app state (typing, presence, messages) changes.
 */
@Composable private fun ChannelListRow(
    channel: Channel,
    spaceId: String,
    demo: Boolean,
    selected: Boolean,
    unread: Boolean,
    kind: RowVoice,
    people: List<Participant>,
    available: Boolean?,
    joinAction: VoiceJoinAction,
    /** Only your call's row gets the voice state; the rest skip while a call updates. */
    voice: VoiceState?,
    callStartedAt: Long?,
    roomStartedAt: Long?,
    account: Account?,
    accountId: String?,
    /** Your bits in the space: the menu's Invite people and Channel settings follow them. */
    spaceBits: Long,
    // Notifications and Mute are for account spaces, never the demo.
    notifiable: Boolean,
    settings: NotificationSettings?,
    now: Instant,
    notificationSaving: Set<String>,
    notificationError: String?,
    viewModel: CaperViewModel,
    show: (Overlay) -> Unit,
    joinVoice: (Channel) -> Unit,
    closeNavigation: (() -> Unit)?,
) {
    val channelVoice = channel.joined && BuildConfig.ENABLE_NATIVE_VOICE
    var channelMenuOpen by remember(channel.id) { mutableStateOf(false) }
    var channelMenuPage by remember(channel.id) { mutableStateOf(NotificationMenuPage.Main) }
    val closeChannelMenu = { channelMenuOpen = false; channelMenuPage = NotificationMenuPage.Main }
    // A muted space dims its channels; the bell marks a channel's own mute.
    val channelMuted = settings?.channelMuted(spaceId, channel.id, now) == true
    val ownMute = settings?.override(channelKey(channel.id))?.mutedUntil?.let { muteActive(it, now) } == true
    LaunchedEffect(channel.id, channel.joined, demo, accountId, available) {
        if (channel.joined && BuildConfig.ENABLE_NATIVE_VOICE && available == null) viewModel.checkVoiceAvailability(channel)
    }
    val navGlow = LocalNavGlow.current
    val openChannel: () -> Unit = { viewModel.selectChannel(channel); closeNavigation?.invoke() }
    // The channel options menu, at the end of the row or of its voice card's title.
    val options: @Composable RowScope.() -> Unit = {
        val canInvite = spaceBits.holds(Permission.CREATE_INVITES)
        val canOpenSettings = spaceBits and (Permission.MANAGE_CHANNELS or Permission.MANAGE_ROLES or Permission.VIEW_SETTINGS) != 0L
        if (canInvite || canOpenSettings || notifiable || (channel.joined && !demo)) Box {
            LabelTooltip("Channel options") {
                val interactions = remember { MutableInteractionSource() }
                IconButton({ channelMenuOpen = true; if (notifiable) viewModel.refreshNotificationSettings() }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_ellipsis), "${channel.name} channel menu", Modifier.size(18.dp).iconMotion(IconMotion.More, interactions), tint = TextMuted) }
            }
            DropdownMenu(channelMenuOpen, closeChannelMenu, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                val settingsItem: @Composable () -> Unit = {
                    if (canInvite && !channel.private && !channel.direct) DropdownMenuItem(text = { Text("Invite people…", fontSize = 13.sp) }, onClick = { closeChannelMenu(); show(Overlay.InvitePeople(channel.id)) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_user_plus) })
                    if (canOpenSettings) DropdownMenuItem(text = { Text("Channel settings", fontSize = 13.sp) }, onClick = { closeChannelMenu(); show(Overlay.ManageChannel(channel)) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_settings) })
                }
                val leaveItem: @Composable () -> Unit = {
                    if (channel.joined && !demo) DropdownMenuItem(text = { Text("Leave channel", fontSize = 13.sp) }, onClick = { closeChannelMenu(); show(Overlay.LeaveChannel(channel)) }, modifier = Modifier.semantics { contentDescription = "Leave ${channel.name}" },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_log_out) })
                }
                if (notifiable) ScopeMenuContent(
                    channelMenuPage, { channelMenuPage = it }, "channel", settings?.override(channelKey(channel.id)), settings?.inheritedLevel(spaceId),
                    { viewModel.setChannelNotifications(spaceId, channel.id, it) }, closeChannelMenu,
                    saving = channelKey(channel.id) in notificationSaving,
                    spaceMuted = settings?.spaceMuted(spaceId, now) == true, fontSize = 13.sp, before = settingsItem, after = leaveItem,
                ) else { settingsItem(); leaveItem() }
            }
        }
    }
    val marks: @Composable RowScope.() -> Unit = {
        if (unread) Box(Modifier.padding(horizontal = 6.dp).size(6.dp).background(Text, CircleShape).semantics { contentDescription = "Unread activity" })
        if (ownMute) MutedBell(Modifier.padding(horizontal = 6.dp))
    }
    val rowState: SemanticsPropertyReceiver.() -> Unit = {
        if (selected) this.selected = true
        listOfNotNull("Private".takeIf { channel.private }, "Muted".takeIf { channelMuted }).joinToString(", ").takeIf { it.isNotEmpty() }?.let { stateDescription = it }
    }
    Column(Modifier.fillMaxWidth()) {
        // A live channel is one card in its place (its title row carries the marks and menu); a quiet one is a row.
        if (kind == RowVoice.QUIET) Row(
            Modifier.fillMaxWidth().height(48.dp).clip(MaterialTheme.shapes.small)
                .navGlowRowBounds(navGlow, "ch:${channel.id}")
                .background(if (selected && navGlow?.active != true) TerracottaWash else Color.Transparent),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // The press starts at the row's edge; only the content is inset.
            Row(Modifier.weight(1f).fillMaxHeight().alpha(if (channelMuted) MUTED_ALPHA else 1f)
                .clickable(onClickLabel = "Preview".takeUnless { channel.joined }, role = Role.Button, onClick = openChannel).padding(start = 9.dp)
                // The lock icon is decorative: a private channel says so (web: ", private").
                .semantics(properties = rowState), verticalAlignment = Alignment.CenterVertically) {
                // In a 26dp column like the DM avatars', so a selected or pressed row's wash is about as wide
                // beside the icon as above and below it, and channel names share the DM names' left edge.
                Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) {
                    Icon(if (channel.private) painterResource(R.drawable.lucide_lock_keyhole) else painterResource(R.drawable.lucide_hash), null, Modifier.size(17.dp), tint = if (selected) TerracottaBright else TextMuted)
                }
                Spacer(Modifier.width(9.dp)); Text(channel.name, Modifier.weight(1f), color = if (selected) Text else TextMuted, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                marks()
            }
            // Quiet rows keep their one-tap headphones join; live channels carry presence and Join on their card.
            if (channelVoice) RowVoiceJoin(channel.name, joinAction,
                { joinVoice(channel) }) { viewModel.prepareVoiceJoin(channel) }
            options()
        }
        else ChannelVoiceCard(
            channelName = channel.name,
            people = people,
            isOwnCall = kind == RowVoice.CALL,
            sessionStartedAt = if (kind == RowVoice.CALL) callStartedAt else roomStartedAt,
            voice = voice,
            account = account,
            joinAction = joinAction.takeIf { kind == RowVoice.ROOM },
            open = openChannel,
            join = { joinVoice(channel) },
            prepare = { viewModel.prepareVoiceJoin(channel) },
            isPrivate = channel.private,
            selected = selected,
            titleModifier = Modifier.clip(MaterialTheme.shapes.small).navGlowRowBounds(navGlow, "ch:${channel.id}")
                .background(if (selected && navGlow?.active != true) TerracottaWash else Color.Transparent)
                .alpha(if (channelMuted) MUTED_ALPHA else 1f).semantics(properties = rowState),
            titleMarks = marks,
            titleActions = options,
        )
        NotificationSaveError(notificationError, Modifier.padding(start = 35.dp)) { viewModel.dismissNotificationError(channelKey(channel.id)) }
    }
}

@Composable private fun ChannelSidebar(
    state: AppUiState,
    voice: VoiceState,
    viewModel: CaperViewModel,
    show: (Overlay) -> Unit,
    modifier: Modifier,
    channelsExpanded: Boolean,
    setChannelsExpanded: (Boolean) -> Unit,
    browsing: Boolean,
    setBrowsing: (Boolean) -> Unit,
    pendingVoiceJoin: VoiceJoinIntent?,
    voicePermissionError: String?,
    dismissVoicePermissionError: () -> Unit,
    joinVoice: (Channel) -> Unit,
    leaveVoice: () -> Unit,
    showAccountBar: Boolean = true,
    /** Phones only: Browse closes once a conversation opens. */
    closeNavigation: (() -> Unit)? = null,
) {
    val settings = state.notificationSettings
    val now = rememberMuteClock(settings)
    val detail = state.selectedSpace
    val owner = state.account != null && state.account.id == detail?.space?.ownerId
    val spaceBits = state.spaceBits
    val manageChannels = spaceBits.holds(Permission.MANAGE_CHANNELS)
    val channelCount = detail?.channels?.size ?: 0
    val canCreateChannel = detail != null && state.limits?.let { channelCount < it.channelsPerSpace } == true
    var channelMenuOpen by remember(detail?.space?.id) { mutableStateOf(false) }
    var channelQuery by remember(detail?.space?.id) { mutableStateOf("") }
    // Keep the two long lists independently reachable.  Persist a proportion rather
    // than pixels so a rotation or freeform-window resize retains the intent.
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("layout", android.content.Context.MODE_PRIVATE) }
    var channelsShare by rememberSaveable(detail?.space?.id) {
        mutableFloatStateOf(preferences.getFloat("channelSidebarChannelsShare", 0.5f).takeIf { it.isFinite() && it > 0f && it < 1f } ?: 0.5f)
    }
    // Collapsed categories, by ID, are remembered on this device across spaces and restarts (web).
    var collapsedCategories by remember(preferences) { mutableStateOf(preferences.getStringSet(COLLAPSED_CATEGORIES_KEY, null).orEmpty().toSet()) }
    val setCategoryCollapsed = { id: String, collapsed: Boolean ->
        collapsedCategories = if (collapsed) collapsedCategories + id else collapsedCategories - id
        preferences.edit().putStringSet(COLLAPSED_CATEGORIES_KEY, collapsedCategories).apply()
    }
    // Your call's row becomes its call card when its channel is listed here.
    val callRowId = callRowChannelId(detail, voice)
    val navGlow = LocalNavGlow.current
    Column(modifier.fillMaxHeight().background(SurfaceSidebar).navGlowSidebar(navGlow)) {
        // Web: the space name and its menu stay put while a long channel list scrolls.
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp).onGloballyPositioned { coords ->
            if (navGlow != null) navGlow.headerBottomInRoot = coords.boundsInRoot().bottom
        }) {
            Row(Modifier.fillMaxWidth().heightIn(min = 42.dp), verticalAlignment = Alignment.CenterVertically) {
                if (detail != null && !detail.space.demo) Box(Modifier.weight(1f)) {
                    // Web: the space name opens a menu with Space settings (owners) or Leave space,
                    // plus Notifications and Mute.
                    var spaceMenuOpen by remember(detail.space.id) { mutableStateOf(false) }
                    var spaceMenuPage by remember(detail.space.id) { mutableStateOf(NotificationMenuPage.Main) }
                    val closeSpaceMenu = { spaceMenuOpen = false; spaceMenuPage = NotificationMenuPage.Main }
                    val spaceMuted = settings?.spaceMuted(detail.space.id, now) == true
                    Row(Modifier.fillMaxWidth().heightIn(min = 42.dp).clip(MaterialTheme.shapes.small)
                        .clickable(role = Role.Button) { spaceMenuOpen = true; viewModel.refreshNotificationSettings() }
                        .semantics(mergeDescendants = true) {
                            contentDescription = "${detail.space.name}${if (detail.space.official) ", official" else ""} actions"; if (spaceMuted) stateDescription = "Muted"
                        },
                        verticalAlignment = Alignment.CenterVertically) {
                        Text(detail.space.name, Modifier.weight(1f, fill = false), fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (detail.space.official) OfficialBadgeIcon(Modifier.padding(start = 6.dp))
                        if (spaceMuted) MutedBell(Modifier.padding(start = 6.dp))
                        Spacer(Modifier.width(6.dp))
                        Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(16.dp), tint = TextMuted)
                    }
                    DropdownMenu(spaceMenuOpen, closeSpaceMenu, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                        ScopeMenuContent(
                            spaceMenuPage, { spaceMenuPage = it }, "space", settings?.override(spaceKey(detail.space.id)), settings?.inheritedLevel(),
                            { viewModel.setSpaceNotifications(detail.space.id, it) }, closeSpaceMenu,
                            saving = spaceKey(detail.space.id) in state.notificationSaving,
                            before = {
                                if (state.unreadSpaces.any { it.id == detail.space.id && it.channels.isNotEmpty() }) {
                                    DropdownMenuItem(
                                        text = { Text("Mark as read") },
                                        onClick = { closeSpaceMenu(); viewModel.markSpaceRead(detail.space.id) },
                                        leadingIcon = { MenuItemIcon(R.drawable.lucide_check) },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text(if (browsing) "Joined channels" else "Browse channels") },
                                    onClick = {
                                        setBrowsing(!browsing)
                                        channelQuery = ""
                                        closeSpaceMenu()
                                    },
                                    leadingIcon = { MenuItemIcon(if (browsing) R.drawable.lucide_hash else R.drawable.lucide_search) },
                                )
                            },
                            after = {
                                if (spaceBits.holds(Permission.CREATE_INVITES)) DropdownMenuItem({ Text("Invite people…") }, { closeSpaceMenu(); show(Overlay.InvitePeople()) },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_user_plus) })
                                pictureOf(detail.space.iconAsset, detail.space.iconUrl)?.let { icon ->
                                    DropdownMenuItem({ Text("Copy space icon link") }, {
                                        closeSpaceMenu()
                                        // Android 13+ shows its own clipboard confirmation.
                                        val copied = runCatching {
                                            context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Space icon link", icon.url))
                                        }.isSuccess
                                        if (!copied) android.widget.Toast.makeText(context, "Couldn’t copy. Try again.", android.widget.Toast.LENGTH_SHORT).show()
                                        else if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.TIRAMISU) android.widget.Toast.makeText(context, "Space icon link copied.", android.widget.Toast.LENGTH_SHORT).show()
                                    }, leadingIcon = { MenuItemIcon(R.drawable.lucide_link) })
                                }
                                if (spaceBits and Permission.SETTINGS_ACCESS != 0L) DropdownMenuItem({ Text("Space settings") }, { closeSpaceMenu(); show(Overlay.ManageSpace) },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_settings) })
                                // The owner can't leave their own space.
                                if (!owner) DropdownMenuItem({ Text("Leave space", color = ErrorText) }, { closeSpaceMenu(); show(Overlay.LeaveSpace) },
                                    leadingIcon = { MenuItemIcon(R.drawable.lucide_log_out, ErrorText) })
                            },
                        )
                    }
                } else Text("Caper", Modifier.weight(1f), fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (closeNavigation != null) LabelTooltip("Close") {
                    val interactions = remember { MutableInteractionSource() }
                    IconButton(closeNavigation, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Close navigation", Modifier.iconMotion(IconMotion.Close, interactions), tint = TextMuted) } }
            }
            if (detail != null) NotificationSaveError(state.notificationErrors[spaceKey(detail.space.id)]) { viewModel.dismissNotificationError(spaceKey(detail.space.id)) }
            HorizontalDivider(color = Border)
        }
        BoxWithConstraints(Modifier.weight(1f)) {
            // On a short window, reserve no more than a third for either list;
            // otherwise each starts with a useful 96dp of visible rows.
            val available = (maxHeight - if (state.account == null) 0.dp else 24.dp).coerceAtLeast(0.dp)
            val minimum = minOf(96.dp, available / 3)
            val minimumShare = if (available > 0.dp) (minimum / available).coerceIn(0f, 0.5f) else 1f / 3
            val clampedShare = channelsShare.coerceIn(minimumShare, 1f - minimumShare)
            val density = LocalDensity.current
            val resizeFocus = remember { FocusRequester() }
            fun saveShare() { preferences.edit().putFloat("channelSidebarChannelsShare", channelsShare).apply() }
            fun resizeShare(value: Float) { channelsShare = value.coerceIn(minimumShare, 1f - minimumShare); saveShare() }
            val dragState = rememberDraggableState { delta ->
                val heightPx = with(density) { available.toPx() }
                if (heightPx > 0f) {
                    channelsShare = (clampedShare + delta / heightPx).coerceIn(minimumShare, 1f - minimumShare)
                }
            }
            Column(Modifier.fillMaxSize()) {
            Column(Modifier.weight(if (state.account == null) 1f else clampedShare).verticalScroll(rememberScrollState())) {
                Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp)) {
            // Visited feedback channel's live room sits above Channels when it has no row here.
            // Your active call always lives in the attached voice drawer inside AccountBar.
            LiveNowSection(
                state, voice, pendingVoiceJoin, joinVoice = joinVoice, prepareVoice = viewModel::prepareVoiceJoin,
                // A visited channel's room is the conversation already open.
                openChannel = { if (state.visit?.channelId != it.id) viewModel.selectChannel(it); closeNavigation?.invoke() },
            )
            if (browsing) OutlinedTextField(channelQuery, { channelQuery = it }, Modifier.fillMaxWidth().padding(top = 8.dp).browseSwipeExcluded(LocalBrowseDrawer.current), singleLine = true, label = { Text("Search channels") })
            Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.weight(1f).heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                        .clickable(role = Role.Button) { setChannelsExpanded(!channelsExpanded) }
                        .semantics {
                            contentDescription = if (channelsExpanded) "Collapse channels" else "Expand channels"
                            stateDescription = if (channelsExpanded) "Expanded" else "Collapsed"
                        },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    DisclosureChevron(channelsExpanded, Modifier.size(18.dp))
                    Text("Channels", color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                    Text((detail?.channels?.count { it.joined } ?: 0).toString(), color = TextMuted, fontSize = 10.sp, style = TabularNumbers)
                }
                if (manageChannels) {
                    LabelTooltip("Create channel") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ show(Overlay.CreateChannel()) }, enabled = canCreateChannel, modifier = Modifier.semantics {
                            if (!canCreateChannel) stateDescription = "Channel limit reached (${state.limits?.channelsPerSpace ?: 100})"
                        }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_plus), "Create channel", Modifier.iconMotion(IconMotion.Plus, interactions), tint = if (canCreateChannel) TextMuted else TextMuted.copy(alpha = 0.4f)) }
                    }
                    Box {
                        LabelTooltip("Channel options") {
                            val interactions = remember { MutableInteractionSource() }
                            IconButton({ channelMenuOpen = true }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_ellipsis), "Channel options", Modifier.iconMotion(IconMotion.More, interactions), tint = TextMuted) } }
                        DropdownMenu(channelMenuOpen, { channelMenuOpen = false }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                            DropdownMenuItem(
                                text = { Text("Create channel", fontSize = 13.sp) },
                                leadingIcon = { MenuItemIcon(R.drawable.lucide_plus) },
                                enabled = canCreateChannel,
                                onClick = { channelMenuOpen = false; show(Overlay.CreateChannel()) },
                            )
                            DropdownMenuItem(
                                text = { Text("Create category", fontSize = 13.sp) },
                                leadingIcon = { MenuItemIcon(R.drawable.lucide_folder_plus) },
                                enabled = (detail?.categories?.size ?: 0) < CATEGORY_LIMIT,
                                onClick = { channelMenuOpen = false; show(Overlay.EditCategory()) },
                            )
                            // Every item has an icon, so the labels line up (web).
                            DropdownMenuItem(
                                text = { Text(if (channelsExpanded) "Collapse channels" else "Expand channels", fontSize = 13.sp) },
                                leadingIcon = { MenuItemIcon(if (channelsExpanded) R.drawable.lucide_chevrons_down_up else R.drawable.lucide_chevrons_up_down) },
                                onClick = { channelMenuOpen = false; setChannelsExpanded(!channelsExpanded) },
                            )
                        }
                    }
                }
            }
            // People often type the name as it is shown, with its `#` (web).
            val channelSearch = channelQuery.trim().trimStart('#').trim()
            val voiceOf = { channel: Channel ->
                if (BuildConfig.ENABLE_NATIVE_VOICE && detail != null) rowVoice(channel, detail.space.demo, state.voiceRosters, callRowId) else RowVoice.QUIET
            }
            // Rows with voice stay listed, in list order, while collapsing or searching hides quiet rows.
            // Collapsing also keeps the open channel, so it never hides where you are (web's `data-open`).
            val openChannelId = state.selectedChannel?.takeIf { !it.direct }?.id
            val listed = detail?.channels?.let { channels ->
                listedChannels(channels, { channelsExpanded && (browsing || it.joined) && it.name.contains(channelSearch, ignoreCase = true) }, voiceOf)
            }
            // Joined channels sit under their category's heading (web); browsing lists every channel in one list.
            val channelSections = remember(detail) { detail?.channelSections().orEmpty() }
            val sections = if (detail == null || browsing) listOf(ChannelSection(null, listed.orEmpty())) else channelSections
            if (browsing && channelsExpanded && listed.isNullOrEmpty()) Text(
                if (channelSearch.isNotEmpty()) "No channels match your search." else "This space has no channels yet.",
                Modifier.padding(horizontal = 8.dp, vertical = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
                color = TextMuted, fontSize = 12.sp,
            )
            // One pass over the unread spaces, instead of one per row.
            val unreadChannelIds = remember(state.unreadSpaces) { state.unreadSpaces.flatMapTo(HashSet()) { space -> space.channels.map { it.id } } }
            // "Hide muted channels" leaves channels with their own mute out of the joined list, except the open
            // channel and your call's; Browse still lists every channel.
            val keptChannels = setOf(state.selectedChannel?.id, callRowId)
            val shownChannelIds = HashSet<String>()
            if (detail != null) sections.forEach { section ->
                val category = section.category
                val open = channelsExpanded && (category == null || category.id !in collapsedCategories)
                val visible = if (browsing) section.channels else section.channels.filterNot { settings.hidesChannel(detail.space.id, it.id, now, keptChannels) }
                val rows = if (category == null && browsing) section.channels
                    else listedChannels(visible, { (open || it.id == openChannelId) && it.joined }, voiceOf)
                // Members see the categories that hold their (shown) channels; channel managers also see empty ones to fill.
                if (category != null && (manageChannels || rows.isNotEmpty() || visible.any { it.joined })) key("category:${category.id}") {
                    CategoryHeading(
                        category, section.channels.count { it.joined }, open, manageChannels, canCreateChannel, state.limits?.channelsPerSpace ?: 100,
                        toggle = {
                            if (!channelsExpanded) { setChannelsExpanded(true); setCategoryCollapsed(category.id, false) }
                            else setCategoryCollapsed(category.id, category.id !in collapsedCategories)
                        },
                        create = { show(Overlay.CreateChannel(category.id)) },
                        edit = { show(Overlay.EditCategory(category)) },
                    )
                }
                rows.forEach { channel ->
                    shownChannelIds.add(channel.id)
                    key(channel.id) {
                    val kind = voiceOf(channel)
                    ChannelListRow(
                        channel, detail.space.id, detail.space.demo,
                        selected = channel.id == state.selectedChannel?.id,
                        unread = channel.id in unreadChannelIds,
                        kind = kind,
                        people = if (kind == RowVoice.CALL) voice.participants else state.voiceRosters[voiceRootKey(detail.space.demo, channel.id)].orEmpty(),
                        available = state.voiceAvailable(channel),
                        joinAction = voiceJoinAction(state, voice, pendingVoiceJoin, channel),
                        voice = voice.takeIf { kind == RowVoice.CALL },
                        callStartedAt = if (kind == RowVoice.CALL) callSessionStartedAt(state, voice) else null,
                        roomStartedAt = state.voiceSessionStartedAt[voiceRootKey(detail.space.demo, channel.id)],
                        account = state.account, accountId = state.account?.id, spaceBits = spaceBits,
                        notifiable = state.account != null && !detail.space.demo,
                        settings = settings, now = now, notificationSaving = state.notificationSaving,
                        notificationError = state.notificationErrors[channelKey(channel.id)],
                        viewModel = viewModel, show = show, joinVoice = joinVoice, closeNavigation = closeNavigation,
                    )
                } }
            }
            val selectedChannel = state.selectedChannel
            val activeChannelVisible = state.selectedDirectId != null || selectedChannel == null ||
                detail == null || selectedChannel.spaceId != detail.space.id || selectedChannel.id in shownChannelIds
            SideEffect { navGlow?.activeRowShown = activeChannelVisible }
            detail?.channelInvitations?.forEach { invitation ->
                Surface(Modifier.fillMaxWidth().padding(top = 8.dp), color = SurfaceRaised, border = BorderStroke(1.dp, TerracottaBorder), shape = CardShape) {
                    Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                        Text("Private invitation · #${invitation.channel.name}", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        Text("${invitation.inviter.displayName} (@${invitation.inviter.username}) invited you to private channel #${invitation.channel.name}.", color = TextMuted, fontSize = 11.sp)
                        Row { TextButton({ viewModel.declineChannelInvitation(invitation) }, enabled = !state.busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Decline") }; Button({ viewModel.acceptChannelInvitation(invitation) }, enabled = !state.busy, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Accept") } }
                    }
                }
            }
            state.openError?.let { error ->
                Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(error, Modifier.weight(1f), color = ErrorText, fontSize = 12.sp)
                    TextButton(viewModel::retryOpening, shape = MaterialTheme.shapes.small) { Text("Retry opening", fontSize = 12.sp) }
                }
            }
                }
            }
            if (state.account != null) {
                // The divider is a slider for TalkBack and keyboard/accessibility
                // services, and a vertical-resize pointer target on mouse devices.
                Box(
                    Modifier.fillMaxWidth().height(24.dp)
                        .browseSwipeExcluded(LocalBrowseDrawer.current)
                        .pointerHoverIcon(PointerIcon(android.view.PointerIcon.getSystemIcon(context, android.view.PointerIcon.TYPE_VERTICAL_DOUBLE_ARROW)))
                        .focusRequester(resizeFocus)
                        .onPreviewKeyEvent { event ->
                            if (event.type != KeyEventType.KeyDown) false else {
                                val step = 10f / available.value.coerceAtLeast(1f)
                                val next = when (event.key) {
                                    Key.DirectionUp -> clampedShare - step
                                    Key.DirectionDown -> clampedShare + step
                                    Key.MoveHome -> minimumShare
                                    Key.MoveEnd -> 1f - minimumShare
                                    else -> null
                                }
                                if (next == null) false else { resizeShare(next); true }
                            }
                        }
                        .focusable()
                        .draggable(dragState, Orientation.Vertical, onDragStarted = { resizeFocus.requestFocus() }, onDragStopped = { saveShare() })
                        .pointerInput(minimumShare) {
                            detectTapGestures(onTap = { resizeFocus.requestFocus() }, onDoubleTap = { resizeShare(0.5f); resizeFocus.requestFocus() })
                        }
                        .semantics {
                            contentDescription = "Channels and direct messages divider"
                            stateDescription = "${(clampedShare * 100).toInt()} percent channels"
                            progressBarRangeInfo = ProgressBarRangeInfo(clampedShare, minimumShare..1f - minimumShare)
                            setProgress { resizeShare(it); true }
                            customActions = listOf(CustomAccessibilityAction("Reset channel and direct message heights") { resizeShare(0.5f); true })
                        },
                    contentAlignment = Alignment.Center,
                ) { HorizontalDivider(Modifier.fillMaxWidth().padding(horizontal = 16.dp), color = Border) }
                Column(Modifier.weight(1f - clampedShare).verticalScroll(rememberScrollState())) {
                Spacer(Modifier.height(6.dp))
                // The heading starts on the avatars' left edge (row 16dp + inset 9dp + avatar margin 3dp).
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 28.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Direct messages", Modifier.weight(1f), color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                    LabelTooltip("New message") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ show(Overlay.StartDirect) }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_plus), "New direct message", Modifier.iconMotion(IconMotion.Plus, interactions), tint = TextMuted) } }
                }
                // Requests sit at the top of the section and never add to unread dots.
                val requests = messageRequests(state.directConversations)
                // Web: open while one of the requests is shown, unless a tap chose otherwise.
                val requestsShown = state.requestsOpen ?: requests.any { it.id == state.selectedDirectId }
                MessageRequestsSection(requests, state.selectedDirectId, requestsShown,
                    { viewModel.setRequestsOpen(!requestsShown) }) { request -> viewModel.selectDirect(request); closeNavigation?.invoke() }
                val selfDirect = state.directConversations.firstOrNull { it.isSelf(state.account.id) }
                val selfSelected = selfDirect != null && selfDirect.id == state.selectedDirectId
                LaunchedEffect(state.account.avatarAsset, state.account.avatarUrl) {
                    pictureOf(state.account.avatarAsset, state.account.avatarUrl)?.let { SpaceGlowColors.sample(context, it) }
                }
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 44.dp).clip(MaterialTheme.shapes.small)
                    .then(if (selfDirect != null) Modifier.navGlowRowBounds(navGlow, "dm:${selfDirect.id}", dmAvatarAsset = state.account.avatarAsset, isDm = true) else Modifier)
                    .background(if (selfSelected && navGlow?.active != true) TerracottaWash else Color.Transparent)
                    .clickable(enabled = !state.busy, role = Role.Button) { viewModel.openSelfDirect(); closeNavigation?.invoke() }
                    .semantics { if (selfSelected) selected = true }.padding(horizontal = 9.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Avatar(state.account.displayName ?: state.account.username ?: "You", 20.dp, modifier = Modifier.padding(horizontal = 3.dp), avatarId = state.account.avatarId,
                        avatarAsset = state.account.avatarAsset, avatarUrl = state.account.avatarUrl)
                    Spacer(Modifier.width(9.dp))
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        Text(state.account.displayName ?: state.account.username ?: "You", Modifier.weight(1f, fill = false), color = if (selfSelected || selfDirect?.let(::directUnread) == true) Text else TextMuted, fontSize = 13.sp, fontWeight = if (selfDirect?.let(::directUnread) == true) FontWeight.Bold else FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Spacer(Modifier.width(6.dp)); Text("you", color = TextMuted, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                    }
                    if (selfDirect?.let(::directUnread) == true)
                        DirectUnreadBadge(selfDirect.unreadCount)
                }
                val blockedIds = state.blockedIds
                mainDirects(state.directConversations).filter { !it.isSelf(state.account.id) }.forEach { direct ->
                    key(direct.id) {
                        val selected = state.selectedDirectId == direct.id
                        val muted = settings?.directMuted(direct.id, now) == true
                        val group = direct.group
                        val title = direct.title
                        // A muted DM shows no unread dot.
                        val unread = directUnread(direct) && !muted && direct.peer?.id !in blockedIds
                        var optionsOpen by remember(direct.id) { mutableStateOf(false) }
                        val openOptions = { optionsOpen = true; viewModel.refreshNotificationSettings() }
                        val dmAvatarMember = direct.peer ?: group?.others(state.account.id)?.firstOrNull()
                        val dmAvatarAsset = dmAvatarMember?.avatarAsset
                        val dmAvatarUrl = dmAvatarMember?.avatarUrl
                        LaunchedEffect(dmAvatarAsset, dmAvatarUrl) {
                            pictureOf(dmAvatarAsset, dmAvatarUrl)?.let { SpaceGlowColors.sample(context, it) }
                        }
                        // Options: the ⋯ button, or a long press like message actions.
                        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 44.dp).clip(MaterialTheme.shapes.small)
                            .navGlowRowBounds(navGlow, "dm:${direct.id}", dmAvatarAsset = dmAvatarAsset, isDm = true)
                            .background(if (selected && navGlow?.active != true) TerracottaWash else Color.Transparent)
                            .combinedClickable(role = Role.Button, onLongClick = openOptions, onLongClickLabel = "Options for $title") {
                                viewModel.selectDirect(direct); closeNavigation?.invoke()
                            }.semantics { if (selected) this.selected = true }.padding(start = 9.dp),
                            verticalAlignment = Alignment.CenterVertically) {
                            Row(Modifier.weight(1f).alpha(if (muted) MUTED_ALPHA else 1f).semantics { if (muted) stateDescription = "Muted" }, verticalAlignment = Alignment.CenterVertically) {
                                val peer = direct.peer
                                if (group != null) GroupAvatar(group, state.account.id, 20.dp, Modifier.padding(horizontal = 3.dp))
                                else Avatar(title, 20.dp, modifier = Modifier.padding(horizontal = 3.dp), avatarId = peer?.avatarId,
                                    avatarAsset = peer?.avatarAsset, avatarUrl = peer?.avatarUrl)
                                Spacer(Modifier.width(9.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(title, color = if (selected || unread) Text else TextMuted, fontSize = 13.sp, fontWeight = if (unread) FontWeight.Bold else FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    // Web: a blocked person or an unanswered request says so in place of the username; a group lists its members.
                                    Text(when {
                                        group != null -> group.others(state.account.id).joinToString(", ") { "@${it.username}" }
                                        direct.blocked || peer?.id in blockedIds -> "Blocked"
                                        direct.outgoing -> "Request sent"
                                        else -> "@${peer?.username}"
                                    }, color = TextMuted, fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                if (muted) MutedBell(Modifier.padding(start = 6.dp))
                            }
                            if (unread) DirectUnreadBadge(direct.unreadCount)
                            Box {
                                LabelTooltip("Options") {
                                    val interactions = remember { MutableInteractionSource() }
                                    IconButton(openOptions, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_ellipsis), "$title options", Modifier.size(18.dp).iconMotion(IconMotion.More, interactions), tint = TextMuted) } }
                                DirectOptionsMenu(optionsOpen, { optionsOpen = false }, settings?.override(directKey(direct.id)), settings != null && directKey(direct.id) !in state.notificationSaving,
                                    leaveGroup = if (group != null) { { show(Overlay.LeaveGroup(direct.id)) } } else null) {
                                    viewModel.setDirectNotifications(direct.id, it)
                                }
                            }
                        }
                        NotificationSaveError(state.notificationErrors[directKey(direct.id)], Modifier.padding(horizontal = 25.dp)) { viewModel.dismissNotificationError(directKey(direct.id)) }
                    }
                }
                // Laid out like a DM row: the + centred in the 26dp avatar column, the label on the names' edge.
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 44.dp).clip(MaterialTheme.shapes.small).clickable(role = Role.Button) {
                    show(Overlay.StartDirect)
                }.padding(horizontal = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) { Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(17.dp), tint = TextMuted) }
                    Spacer(Modifier.width(9.dp))
                    Text("New message", Modifier.weight(1f), color = TextMuted, fontSize = 13.sp)
                }
                }
            }
            }
        }
        // Voice errors keep their panel above the account bar, with a dismiss button.
        (voicePermissionError ?: voice.error)?.let { error -> VoiceErrorBanner(error, dismissVoicePermissionError) }
        if (showAccountBar) AccountBar(state, voice, viewModel, show, leaveVoice = leaveVoice, closeNavigation = closeNavigation)
    }
}

/** Web's voice error row, in the sidebar above the account bar or (on phones) above the composer; dismissing clears the call's error too. */
@Composable private fun VoiceErrorBanner(error: String, dismiss: () -> Unit) {
    Surface(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), color = SurfaceRaised, border = BorderStroke(1.dp, Border), shape = MaterialTheme.shapes.small) {
        Row(Modifier.padding(start = 10.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(error, Modifier.weight(1f).padding(vertical = 8.dp), color = ErrorText, fontSize = 11.sp)
            val interactions = remember { MutableInteractionSource() }
            IconButton({ dismiss(); VoiceCallService.clearError() }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Dismiss voice error", Modifier.size(16.dp).iconMotion(IconMotion.Close, interactions), tint = TextMuted) }
        }
    }
}

/** Muted spaces, channels and DMs are dimmed in the sidebar. */
private const val MUTED_ALPHA = 0.5f

private const val COLLAPSED_CATEGORIES_KEY = "collapsedChannelCategories"

/**
 * Web's category heading: chevron, emoji, name and joined-channel count toggle it; channel managers also get
 * "Create channel in <name>" and "Edit category".
 */
@Composable private fun CategoryHeading(
    category: ChannelCategory, count: Int, open: Boolean, manage: Boolean, canCreateChannel: Boolean, channelLimit: Int,
    toggle: () -> Unit, create: () -> Unit, edit: () -> Unit,
) {
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                .clickable(role = Role.Button, onClick = toggle)
                .semantics(mergeDescendants = true) {
                    contentDescription = "${category.name}, $count ${if (count == 1) "channel" else "channels"}"
                    stateDescription = if (open) "Expanded" else "Collapsed"
                },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            DisclosureChevron(open, Modifier.size(18.dp))
            category.emoji?.let { EmojiImage(it, null, Modifier.size(16.dp)) }
            Text(category.name, Modifier.weight(1f, fill = false), color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(count.toString(), color = TextMuted, fontSize = 10.sp, style = TabularNumbers)
        }
        if (manage) {
            val interactions = remember { MutableInteractionSource() }
            IconButton(create, enabled = canCreateChannel, modifier = Modifier.semantics {
                if (!canCreateChannel) stateDescription = "Channel limit reached ($channelLimit)"
            }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_plus), "Create channel in ${category.name}", Modifier.iconMotion(IconMotion.Plus, interactions), tint = if (canCreateChannel) TextMuted else TextMuted.copy(alpha = 0.4f)) }
            val editInteractions = remember { MutableInteractionSource() }
            IconButton(edit, interactionSource = editInteractions) { Icon(painterResource(R.drawable.lucide_settings), "Edit category ${category.name}", Modifier.size(18.dp).iconMotion(IconMotion.Gear, editInteractions), tint = TextMuted) }
        }
    }
}

/** Web's disclosure chevron: it turns between collapsed (toward the reading direction) and expanded rather than swapping icons. */
@Composable internal fun DisclosureChevron(expanded: Boolean, modifier: Modifier = Modifier) {
    val collapsed = if (LocalLayoutDirection.current == LayoutDirection.Rtl) 90f else -90f
    val turn by animateFloatAsState(if (expanded) 0f else collapsed, tween(150), label = "chevron")
    Icon(painterResource(R.drawable.lucide_chevron_down), null, modifier.graphicsLayer { rotationZ = turn }, tint = TextMuted)
}

/** Phones' line under the conversation name: "N members · M in voice", leaving out parts that don't apply. */
internal fun headerSubtitle(members: Int?, inVoice: Int): String = listOfNotNull(
    members?.let { "$it ${if (it == 1) "member" else "members"}" },
    inVoice.takeIf { it > 0 }?.let { "$it in voice" },
).joinToString(" · ")

/** Web's voice-stack faces: up to [limit] small avatars, each overlapping the one before. */
@Composable internal fun VoiceFaces(people: List<Participant>, limit: Int, size: Dp, ring: Color, speaking: Set<String> = emptySet()) {
    val shown = people.take(limit)
    if (shown.isEmpty()) return
    val step = size - 6.dp
    Box(Modifier.size(width = step * (shown.size - 1) + size, height = size).clearAndSetSemantics {}) {
        shown.forEachIndexed { index, participant ->
            key(participant.id) {
                // The ring in the surrounding surface colour separates overlapping faces.
                Avatar(participant.name, size, Modifier.offset(x = step * index),
                    avatarId = participant.avatarId, speaking = participant.id in speaking,
                    avatarAsset = participant.avatarAsset, avatarUrl = participant.avatarUrl, outline = BorderStroke(1.5.dp, ring))
                // Who is sharing their screen in this room.
                if (participant.sharingScreen) ScreenShareBadge(Modifier.offset(x = step * index + size - size * 9 / 16, y = (-3).dp).zIndex(1f), size = size * 9 / 16 + 2.dp, ring = ring)
            }
        }
    }
}

/** One person in the member list; it takes only what it shows. */
@Composable private fun MemberRow(member: Member, presence: String?, presenceLive: Boolean, quiet: Boolean, ring: Color, open: (Member) -> Unit, dot: Boolean = true,
    /** Their highest colored role's color, for the name. */
    nameColor: Color? = null) {
    val offline = presence == "offline"
    val opacity = if (offline) 0.6f else 1f
    // 8dp on every side of the 30dp avatar, so a pressed row's highlight is even around it.
    Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
        .clickable(role = Role.Button, onClickLabel = "Open profile for ${member.displayName}") { open(member) }
        .padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.alpha(opacity)) {
            Avatar(member.displayName, 30.dp, avatarId = member.avatarId, avatarAsset = member.avatarAsset, avatarUrl = member.avatarUrl)
            // Members past the watched ones ("More members") show no status.
            if (dot) PresenceDot(presence, presenceLive, ring, Modifier.align(Alignment.BottomEnd))
        }
        Spacer(Modifier.width(10.dp))
        Text(member.displayName, modifier = Modifier.alpha(opacity), color = nameColor ?: if (quiet && !offline) TextMuted else Text, fontSize = 12.sp,
            fontWeight = if (quiet) FontWeight.Medium else FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable private fun MemberPresencePanel(state: AppUiState, viewModel: CaperViewModel, modifier: Modifier, compact: Boolean = false, close: (() -> Unit)? = null) {
    val members = state.selectedSpace?.members ?: return
    val detail = state.selectedSpace ?: return
    var profile by remember(detail.space.id) { mutableStateOf<MentionCard?>(null) }
    var query by remember(detail.space.id) { mutableStateOf("") }
    var searching by remember(detail.space.id) { mutableStateOf(false) }
    val searchFocus = remember { FocusRequester() }
    LaunchedEffect(searching) { if (searching) searchFocus.requestFocus() }
    // A private channel's readers lead the list in their own group.
    val channel = state.selectedChannel
    val groups = remember(detail, channel?.id) { detail.memberGroups(channel?.id) }
    // A large space lists one page at a time (web's MemberPresence): later pages load at the list's end and
    // search asks the server. Small spaces and old servers have no pages and list as before.
    val pages = currentMemberPages(detail, state.memberPages)
    val paged = pages != null
    // Null while a large space's search waits for the server.
    val shown = remember(detail, channel?.id, query, pages) { if (pages == null) detail.memberOrder(channel?.id, query) else shownMembers(detail, pages, query) }
    val firstPage = remember(detail.members) { detail.members.mapTo(HashSet()) { it.id } }
    val watched = remember(pages, firstPage) { pages?.watched(firstPage)?.toHashSet().orEmpty() }
    // The first page's status comes from the space's presence, later pages' from their id subscriptions;
    // loaded members past those have none and list under "More members".
    fun unwatched(member: Member) = member.id !in firstPage && member.id !in watched
    // Your own row shows the status you picked at once, as your account avatar does, before the presence snapshot.
    val dndLabel = rememberDndLabel(state.notificationSettings?.pausedUntil)
    val ownId = state.account?.id
    val presence by viewModel.presence.collectAsStateWithLifecycle()
    val ownPresence = ownId?.let { state.notificationSettings?.let { ownStatus(it.presence, dndLabel != null).shownPresence() } }
    fun statusOf(member: Member): String? =
        if (ownPresence != null && member.id == ownId && !unwatched(member)) ownPresence
        else if (member.id in firstPage) presence[member.id] else if (member.id in watched) pages?.statuses?.get(member.id) else null
    LaunchedEffect(query, paged) {
        if (!paged) return@LaunchedEffect
        if (query.isNotBlank()) delay(250)
        viewModel.searchMembers(query)
    }
    // Rows keep one click handler, so state changes elsewhere don't recompose them.
    val currentState by rememberUpdatedState(state)
    val openProfile = remember(detail.space.id) { { member: Member ->
        val known = currentState.selectedSpace?.members.orEmpty().any { it.id == member.id }
        // A later page's member isn't in the space payload: their card comes from the row itself.
        profile = if (known) mentionCard(member.id, member.username, currentState) else MentionCard(member.id, member.username, member.displayName,
            member.avatarId, self = member.id == (currentState.account?.id ?: currentState.chatAuthorId), member.avatarAsset, member.avatarUrl, member.admin)
    } }
    Column(modifier.background(SurfaceSidebar).then(if (compact) Modifier else Modifier)) {
        // The heading starts where the rows' avatars do (list and row insets, 8dp each).
        Row(Modifier.fillMaxWidth().height(54.dp).padding(start = 16.dp, end = if (close != null) 4.dp else 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Members", Modifier.padding(end = 6.dp), color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Bold)
            if (!detail.space.demo) Text((detail.memberCount ?: members.size).toString(), color = TextMuted, fontSize = 10.sp, style = TabularNumbers)
            Spacer(Modifier.weight(1f))
            if (!detail.space.demo && !searching) LabelTooltip("Search members") {
                val interactions = remember { MutableInteractionSource() }
                IconButton({ searching = true }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_search), "Search members", Modifier.iconMotion(IconMotion.Search, interactions), tint = TextMuted) }
            }
            if (close != null) LabelTooltip("Close") {
                val interactions = remember { MutableInteractionSource() }
                IconButton({ close(); viewModel.returnFocusToComposer(null) }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Close member list", Modifier.iconMotion(IconMotion.Close, interactions), tint = TextMuted) }
            }
        }
        HorizontalDivider(color = Border)
        if (searching) Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                BasicTextField(query, { query = it }, Modifier.weight(1f).focusRequester(searchFocus).onPreviewKeyEvent {
                    if (it.key == Key.Escape) { query = ""; searching = false; viewModel.returnFocusToComposer(null); true } else false
                }, singleLine = true, textStyle = TextStyle(color = Text, fontSize = 12.sp), decorationBox = { inner ->
                    if (query.isEmpty()) Text("Name or username", color = TextMuted, fontSize = 12.sp)
                    inner()
                })
                val interactions = remember { MutableInteractionSource() }
                IconButton({ query = ""; searching = false; viewModel.returnFocusToComposer(null) }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Clear and close member search", Modifier.iconMotion(IconMotion.Close, interactions), tint = TextMuted) }
        }
        if (detail.space.demo) Text("General is open to everyone. People in voice appear in the channel sidebar.", Modifier.padding(16.dp), color = TextMuted, fontSize = 11.sp, lineHeight = 16.sp)
        else if (members.isEmpty()) Text("No members to show.", Modifier.padding(16.dp), color = TextMuted, fontSize = 11.sp)
        else if (state.presenceLoading) Text("Loading members…", Modifier.padding(16.dp), color = TextMuted, fontSize = 11.sp)
        else LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp)) {
            // The same space above and below every label: rows have 8dp around their avatars,
            // and the list's 8dp top inset stands in for that above the first label.
            @Composable fun GroupLabel(title: String, count: Int, primary: Boolean) {
                Row(Modifier.padding(horizontal = 8.dp, vertical = 6.dp).semantics { heading() },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(title, color = if (primary) Text else TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(count.toString(), color = TextMuted, fontSize = 10.sp, style = TabularNumbers)
                }
            }
            fun androidx.compose.foundation.lazy.LazyListScope.presenceSections(visible: List<Member>, quiet: Boolean, ring: Color) {
                val online = mutableListOf<Member>()
                val offline = mutableListOf<Member>()
                val unavailable = mutableListOf<Member>()
                val more = mutableListOf<Member>()
                for (member in visible) {
                    val isUnwatched = unwatched(member)
                    when (statusOf(member)) {
                        "online", "idle", "dnd" -> online.add(member)
                        "offline" -> offline.add(member)
                        else -> if (!isUnwatched) unavailable.add(member)
                    }
                    if (isUnwatched) more.add(member)
                }
                val sections = listOf(
                    "Online" to online,
                    "Offline" to offline,
                    "Status unavailable" to unavailable,
                    "More members" to more,
                )
                sections.forEach { (title, rows) ->
                    if (rows.isNotEmpty()) {
                        item(key = "${quiet}-$title", contentType = "label") { GroupLabel(title, rows.size, primary = false) }
                        items(rows, key = { it.id }, contentType = { "member" }) { member ->
                            val status = statusOf(member)
                            MemberRow(member, status, state.presenceLive || (ownPresence != null && member.id == ownId), quiet = quiet || status == "offline", ring = ring, open = openProfile, dot = !unwatched(member),
                                nameColor = roleColor(detail.nameColor(member)))
                        }
                    }
                }
            }
            if (shown == null) item(key = "searching") { Text("Searching…", Modifier.padding(8.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 11.sp) }
            else if (groups != null) {
                val readers = groups.first.map { it.id }.toSet()
                val top = shown.filter { it.id in readers }
                val rest = shown.filter { it.id !in readers }
                // Private readers lead; the rest of the space follows, quieter.
                if (top.isNotEmpty()) {
                    item(key = "in-channel", contentType = "label") { GroupLabel("In #${channel?.name.orEmpty()}", top.size, primary = true) }
                    presenceSections(top, quiet = false, ring = SurfaceSidebar)
                }
                if (rest.isNotEmpty()) {
                    item(key = "others", contentType = "label") { GroupLabel("Others in this space", rest.size, primary = false) }
                    presenceSections(rest, quiet = true, ring = SurfaceSidebar)
                }
            } else {
                presenceSections(shown, quiet = false, ring = SurfaceSidebar)
            }
            if (shown?.isEmpty() == true) item { Text("No matching members.", Modifier.padding(8.dp), color = TextMuted, fontSize = 11.sp) }
            // The list's end loads the next page as it scrolls into view; the button is for keyboards and screen readers.
            if (pages?.next != null && query.isBlank()) item(key = "load-more", contentType = "load-more") {
                LaunchedEffect(pages.extra.size) { viewModel.loadMoreMembers() }
                Box(Modifier.fillMaxWidth().padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
                    TextButton(viewModel::loadMoreMembers, enabled = !pages.loading, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors(TextMuted)) {
                        Text(if (pages.loading) "Loading members…" else "Show more members", fontSize = 12.sp)
                    }
                }
            }
        }
    }
    profile?.let { card ->
        key(card.id) {
            MentionCardSheet(card, { done, failed -> card.username?.let { username ->
                viewModel.messageMentioned(card.id, username, { profile = null; close?.invoke(); done() }, failed)
            } }, state = state, viewModel = viewModel, onMessageSent = { profile = null; close?.invoke() }) { profile = null }
        }
    }
}

@Composable private fun AccountBarAvatar(state: AppUiState, viewModel: CaperViewModel, voice: VoiceState, status: OwnStatus?) {
    val canSpeak = inVoice(voice) && !voice.muted && voice.selfId != null
    val selfSpeaking = if (canSpeak) {
        val liveSpeaking by VoiceCallService.speakingParticipants.collectAsStateWithLifecycle()
        voice.selfId in liveSpeaking || voice.selfId in voice.speakingParticipants
    } else false
    AccountAvatar(state, viewModel, status = status, speaking = selfSpeaking)
}

/** Your avatar with the status you picked ([status], null while settings load); Online shows your live presence. */
@Composable private fun AccountAvatar(state: AppUiState, viewModel: CaperViewModel, status: OwnStatus? = null, speaking: Boolean = false) {
    val name = state.account?.displayName ?: "Guest"
    // Web: account spaces show the server's presence for you; General and guests show local presence.
    val accountPresence = state.account != null && state.selectedSpace?.space?.demo == false
    val lifecycleOwner = LocalLifecycleOwner.current
    var local by remember { mutableStateOf("offline") }
    if (!accountPresence) LaunchedEffect(state.gateway, lifecycleOwner) {
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                local = viewModel.localPresence()
                val wait = viewModel.msUntilIdle() ?: break
                kotlinx.coroutines.delay(wait)
            }
        }
    }
    val accountId = state.account?.id
    // Collected as state (it starts at the current presence); only your own entry recomposes the avatar.
    val presence = viewModel.presence.collectAsStateWithLifecycle()
    val ownServerPresence by remember(accountId, accountPresence) {
        derivedStateOf { if (accountPresence && accountId != null) presence.value[accountId] else null }
    }
    Box {
        Avatar(
            name, 30.dp,
            avatarId = state.account?.avatarId,
            speaking = speaking,
            avatarAsset = state.account?.avatarAsset,
            avatarUrl = state.account?.avatarUrl,
            voiceRing = speaking,
        )
        // Do Not Disturb replaces the presence dot with the moon at the bottom-right corner, matching every other client;
        // Invisible and Idle show what others see, and Online your live presence.
        val chosen = status?.shownPresence()
        val shown = chosen ?: (if (accountPresence) ownServerPresence else local)?.let { if (it == "dnd") "online" else it }
        PresenceDot(shown, live = chosen != null || !accountPresence || state.presenceLive, SurfaceRaised, Modifier.align(Alignment.BottomEnd))
    }
}

/** Web's PresenceDot: 11px with a surface ring, labeled for assistive technology. Do Not Disturb wears a moon instead. */
@Composable private fun PresenceDot(status: String?, live: Boolean, ring: Color, modifier: Modifier = Modifier) {
    val label = presenceLabel(status, live)
    if (status == "dnd") {
        Box(modifier.offset(x = 2.dp, y = 2.dp).size(15.dp).clip(CircleShape).background(ring).padding(2.dp).clip(CircleShape)
            .background(SurfaceRaised).semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
            Icon(painterResource(R.drawable.lucide_moon), null, Modifier.size(8.dp), tint = Text)
        }
        return
    }
    Box(modifier.size(11.dp).clip(CircleShape).background(ring).padding(2.dp).clip(CircleShape)
        .background(when (status) { "online" -> CaperGreen; "idle" -> Idle; "offline" -> OfflineDot; else -> ring })
        .semantics { contentDescription = label })
}

internal fun presenceLabel(status: String?, live: Boolean): String =
    if (status == null) "Status unavailable"
    else (if (status == "dnd") "Do Not Disturb" else status.replaceFirstChar { it.uppercase() }) + if (live) "" else " (last known; reconnecting)"

@Composable private fun AccountBar(
    state: AppUiState,
    voice: VoiceState,
    viewModel: CaperViewModel,
    show: (Overlay) -> Unit,
    leaveVoice: () -> Unit,
    narrow: Boolean = false,
    closeNavigation: (() -> Unit)? = null,
) {
    // Do Not Disturb's end label while it is on (it turns off by itself at the end).
    val dndLabel = state.account?.let { rememberDndLabel(state.notificationSettings?.pausedUntil) }
    // The status you picked; null while settings load or signed out.
    val status = state.account?.let { state.notificationSettings?.let { ownStatus(it.presence, dndLabel != null) } }
    val inCall = inVoice(voice)
    var profileMenuOpen by remember { mutableStateOf(false) }
    // "Update available" above the account bar, as on desktop.
    val updateAvailable by viewModel.phoneUpdate.available.collectAsStateWithLifecycle()
    if (updateAvailable) UpdateAvailableButton(Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp))
    // Match the one-line Material composer, its 20dp radius, and its bottom inset, retaining touch targets.
    Surface(
        Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = if (updateAvailable) 8.dp else 12.dp, bottom = 16.dp),
        color = SurfaceRaised,
        shape = ComposerShape,
        border = BorderStroke(1.dp, Border),
    ) {
        Column {
            if (inCall) {
                AttachedVoiceDrawer(
                    voice = voice,
                    account = state.account,
                    otherSpaceName = voiceDrawerOtherSpaceName(voice, state.selectedSpace?.space?.id),
                    sessionStartedAt = callSessionStartedAt(state, voice),
                    narrow = narrow,
                    open = { viewModel.openVoiceChannel(voice) { closeNavigation?.invoke() } },
                    leave = leaveVoice,
                    // Your call's card in the channel list carries its timer and people.
                    listed = callRowChannelId(state.selectedSpace, voice) != null,
                )
                Box(Modifier.fillMaxWidth().height(1.dp).background(Border))
            }
            Row(Modifier.height(56.dp).padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f).fillMaxHeight()) {
                    BoxWithConstraints(
                        Modifier.fillMaxSize().clip(RoundedCornerShape(RadiusComposer - 4.dp))
                            .clickable(role = Role.Button) {
                                if (state.account == null) viewModel.showLogin()
                                else {
                                    profileMenuOpen = true
                                    viewModel.refreshNotificationSettings()
                                }
                            }
                            .semantics {
                                contentDescription = if (state.account == null) "Sign in to edit your profile"
                                    else "Status and profile for ${state.account.displayName ?: "Guest"}" + when (status) {
                                        null, OwnStatus.Online -> ""
                                        OwnStatus.DoNotDisturb -> ", Do Not Disturb, $dndLabel"
                                        OwnStatus.Idle -> ", Idle"
                                        OwnStatus.Invisible -> ", Invisible"
                                    }
                            }
                            .padding(start = 6.dp, end = 4.dp),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        // Web: where the controls would leave the name a letter or two ("F…"), the
                        // avatar shows alone; the button above still names the account.
                        val nameFits = maxWidth >= 30.dp + 7.dp + 44.dp
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            AccountBarAvatar(state, viewModel, voice, status = status)
                            if (nameFits) {
                                Spacer(Modifier.width(7.dp))
                                Column {
                                    Text(state.account?.displayName ?: "Guest", maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                                    if (status != null && status != OwnStatus.Online) Text(status.label, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 11.sp, color = TextMuted)
                                }
                            }
                        }
                    }
                    if (state.account != null) {
                        ProfileStatusMenu(
                            expanded = profileMenuOpen,
                            onDismiss = { profileMenuOpen = false },
                            state = state,
                            viewModel = viewModel,
                            onEditProfile = { show(Overlay.Profile) },
                        )
                    }
                }
                // Phones use the attached voice drawer's Mute/Deafen controls and Settings → Voice & audio → Audio test for devices/volume.
                if (!narrow && BuildConfig.ENABLE_NATIVE_VOICE) {
                    // Web: mute and deafen wait while the Audio test holds the microphone.
                    AudioSplitControl(input = true, voice = voice)
                    AudioSplitControl(input = false, voice = voice)
                }
                LabelTooltip("User Settings") {
                    val interactions = remember { MutableInteractionSource() }
                    IconButton({ show(Overlay.Settings) }, Modifier.size(40.dp).then(LocalSettingsFocus.current?.let { Modifier.focusRequester(it) } ?: Modifier), interactionSource = interactions) {
                        Icon(painterResource(R.drawable.lucide_settings), "User Settings", Modifier.size(18.dp).iconMotion(IconMotion.Gear, interactions), tint = TextMuted)
                    }
                }
            }
        }
    }
}

@Composable private fun Conversation(
    state: AppUiState,
    voice: VoiceState,
    viewModel: CaperViewModel,
    show: (Overlay) -> Unit,
    narrow: Boolean,
    membersVisible: Boolean,
    toggleMembers: () -> Unit,
    voicePermissionError: String?,
    dismissVoiceError: () -> Unit,
    joinVoice: (Channel) -> Unit,
    pendingVoiceJoin: VoiceJoinIntent?,
    pickFiles: (AttachmentDraftTarget, Boolean) -> Unit,
    /** The empty state's Browse channels. */
    browseChannels: () -> Unit,
    modifier: Modifier = Modifier,
    openNavigation: () -> Unit,
) {
    val threadDrafts = rememberSaveableStateHolder()
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("layout", android.content.Context.MODE_PRIVATE) }
    var preferredWidth by rememberSaveable { mutableFloatStateOf(preferences.getFloat("threadWidth", 400f).coerceIn(300f, 600f)) }
    val density = LocalDensity.current.density
    val resizeFocus = remember { FocusRequester() }
    var resizeFocused by remember { mutableStateOf(false) }
    var resizeDragging by remember { mutableStateOf(false) }
    // Lit while dragging or keyboard-focused; the focus a tap or drag leaves behind stays unlit.
    val keyboardMode = LocalInputModeManager.current.inputMode == InputMode.Keyboard
    BoxWithConstraints(modifier) {
        val maximum = minOf(600f, maxWidth.value - minOf(300f, maxWidth.value / 2))
        val minimum = minOf(300f, maximum)
        val width = preferredWidth.coerceIn(minimum, maximum)
        fun saveWidth() { preferences.edit().putFloat("threadWidth", preferredWidth.coerceIn(300f, 600f)).apply() }
        fun resize(value: Float) { preferredWidth = value.coerceIn(minimum, maximum).coerceAtLeast(300f); saveWidth() }
        val conversationCovered = LocalSpaceGlowPaused.current || (narrow && state.thread != null)
        Row(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalSpaceGlowPaused provides conversationCovered) {
                ChannelConversation(state, voice, viewModel, show, narrow, membersVisible, toggleMembers, voicePermissionError, dismissVoiceError,
                    joinVoice, pendingVoiceJoin, pickFiles, browseChannels, Modifier.weight(1f), openNavigation)
            }
            // The thread opens beside the conversation (web's `.chat-thread-panel`).
            if (!narrow && state.thread != null) Box(Modifier.entrance(MOTION_FAST, dx = 8.dp).width(width.dp).fillMaxHeight()) {
                threadDrafts.SaveableStateProvider("${state.selectedChannel?.id}:${state.thread.rootId}") {
                    ThreadConversation(state, viewModel, pickFiles, Modifier.fillMaxSize())
                }
                Box(Modifier.align(Alignment.CenterStart).width(12.dp).fillMaxHeight()
                    .pointerHoverIcon(PointerIcon(android.view.PointerIcon.getSystemIcon(context, android.view.PointerIcon.TYPE_HORIZONTAL_DOUBLE_ARROW)))
                    .drawBehind { if (resizeDragging || (resizeFocused && keyboardMode)) drawRect(ResizeHighlight, size = Size(1.dp.toPx(), size.height)) }
                    .focusRequester(resizeFocus).onFocusChanged { resizeFocused = it.isFocused }
                    .onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) false else {
                            val next = when (event.key) {
                                Key.DirectionLeft -> width + 10f
                                Key.DirectionRight -> width - 10f
                                Key.MoveHome -> minimum
                                Key.MoveEnd -> maximum
                                else -> null
                            }
                            if (next == null) false else { resize(next); true }
                        }
                    }
                    .focusable()
                    .semantics {
                        contentDescription = "Thread width"
                        stateDescription = "${width.toInt()} dp"
                        progressBarRangeInfo = ProgressBarRangeInfo(width, minimum..maximum)
                        setProgress { resize(it); true }
                        customActions = listOf(CustomAccessibilityAction("Reset thread width") { resize(400f); true })
                    }
                    .draggable(rememberDraggableState { delta ->
                        preferredWidth = (preferredWidth.coerceIn(minimum, maximum) - delta / density).coerceIn(minimum, maximum).coerceAtLeast(300f)
                    }, Orientation.Horizontal, onDragStarted = { resizeDragging = true; resizeFocus.requestFocus() }, onDragStopped = { resizeDragging = false; saveWidth() })
                    .pointerInput(maximum) {
                        detectTapGestures(onTap = { resizeFocus.requestFocus() }, onDoubleTap = { resize(400f); resizeFocus.requestFocus() })
                    })
            }
        }
    }
    if (narrow && state.thread != null) Dialog(onDismissRequest = viewModel::closeThread,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val dialogView = LocalView.current
        SideEffect {
            (dialogView.parent as? androidx.compose.ui.window.DialogWindowProvider)?.window?.apply {
                clearFlags(android.view.WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                setBackgroundDrawableResource(android.R.color.transparent)
                setWindowAnimations(0)
            }
        }
        threadDrafts.SaveableStateProvider("${state.selectedChannel?.id}:${state.thread.rootId}") {
            // Fill before insets; the bars and keyboard area move with the thread surface.
            ThreadConversation(state, viewModel, pickFiles, Modifier.swipeCancelsPresses().entrance(MOTION_FAST, dx = 8.dp).fillMaxSize()
                .background(SurfaceConversation).systemBarsPadding().imePadding(), swipeToClose = true)
        }
    }
}

/** Drop targets retain their composer identity while compression/upload continues elsewhere. */
@Composable private fun Modifier.attachmentDrop(
    enabled: Boolean, target: AttachmentDraftTarget, viewModel: CaperViewModel, dropping: MutableState<Boolean>,
): Modifier {
    val attachable by rememberUpdatedState(enabled)
    val activity = LocalActivity.current
    val dropTarget = remember(viewModel, activity, target, dropping) {
        object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) { dropping.value = true }
            override fun onExited(event: DragAndDropEvent) { dropping.value = false }
            override fun onEnded(event: DragAndDropEvent) { dropping.value = false }
            override fun onDrop(event: DragAndDropEvent): Boolean {
                dropping.value = false
                val drag = event.toAndroidDragEvent()
                val clip = drag.clipData ?: return false
                val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
                if (uris.isEmpty() || !attachable) return false
                activity?.requestDragAndDropPermissions(drag)
                viewModel.addAttachments(uris, target)
                return true
            }
        }
    }
    return dragAndDropTarget({ attachable && FileDrop.carriesFiles(it.mimeTypes()) }, dropTarget)
}

/** The row owns checkbox semantics and input; this indicator has no delayed check/color tween. */
@Composable private fun ThreadBroadcastIndicator(checked: Boolean, enabled: Boolean) {
    val colors = MaterialTheme.colorScheme
    val box = if (!enabled) colors.onSurface.copy(alpha = 0.38f) else if (checked) colors.primary else colors.onSurfaceVariant
    val check = if (enabled) colors.onPrimary else colors.surface
    Box(
        Modifier.padding(12.dp).size(24.dp).padding(2.dp).drawWithCache {
            val corner = androidx.compose.ui.geometry.CornerRadius(RadiusSmall.toPx())
            val strokeWidth = 2.dp.toPx()
            val checkStroke = Stroke(strokeWidth, cap = StrokeCap.Square)
            val borderStroke = Stroke(strokeWidth)
            val inset = 1.dp.toPx()
            val borderTopLeft = Offset(inset, inset)
            val borderSize = Size(size.width - 2 * inset, size.height - 2 * inset)
            val checkPath = Path().apply {
                moveTo(size.width * 0.2f, size.height * 0.5f)
                lineTo(size.width * 0.4f, size.height * 0.7f)
                lineTo(size.width * 0.8f, size.height * 0.3f)
            }
            onDrawBehind {
                if (checked) {
                    drawRoundRect(box, cornerRadius = corner)
                    drawPath(checkPath, check, style = checkStroke)
                } else {
                    drawRoundRect(box, topLeft = borderTopLeft, size = borderSize, cornerRadius = corner, style = borderStroke)
                }
            }
        },
    )
}

@Composable private fun ThreadConversation(
    state: AppUiState, viewModel: CaperViewModel, pickFiles: (AttachmentDraftTarget, Boolean) -> Unit, modifier: Modifier,
    swipeToClose: Boolean = false,
) {
    val thread = state.thread ?: return
    val channel = state.selectedChannel ?: return
    val still = reducedMotion()
    val view = LocalView.current
    val swipeScope = rememberCoroutineScope()
    var swipeOffset by remember(channel.id, thread.rootId) { mutableFloatStateOf(0f) }
    var swipeWidth by remember { mutableIntStateOf(0) }
    var swipeAnimation by remember { mutableStateOf<Job?>(null) }
    val dragThread: (Float) -> Unit = { offset ->
        swipeAnimation?.cancel()
        swipeOffset = offset
    }
    val settleThread: (Boolean) -> Unit = { dismiss ->
        swipeAnimation?.cancel()
        swipeAnimation = swipeScope.launch {
            val destination = if (dismiss) maxOf(swipeWidth.toFloat(), swipeOffset) else 0f
            if (still) swipeOffset = destination
            else androidx.compose.animation.core.animate(swipeOffset, destination, animationSpec = tween(MOTION_FAST, easing = EaseOut)) { value, _ -> swipeOffset = value }
            if (dismiss) viewModel.closeThread()
        }
    }
    val target = AttachmentDraftTarget(channel.id, thread.rootId)
    val files = state.attachmentDrafts[target].orEmpty()
    val edit = state.composerEdit?.takeIf { it.message.channelId == channel.id && it.rootId == thread.rootId }
    val editBlocksAttach = edit?.message?.content?.gif != null
    val canAttach = state.canParticipate && state.uploadsEnabled && state.chatAuthorId != null && !thread.loading && thread.error == null &&
        !state.messagesLoading && state.messagesError == null && state.sessionError == null && state.channelAllows(Permission.ATTACH_FILES) && !editBlocksAttach
    // Send messages in this channel (always in DMs); without it the reply composer is a muted line.
    val canSend = state.channelAllows(Permission.SEND_MESSAGES)
    val dropping = remember(target) { mutableStateOf(false) }
    val draftKey = ConversationDrafts.thread(thread.rootId)
    var draft by rememberSaveable(state.selectedChannel?.id, thread.rootId, stateSaver = TextFieldValue.Saver) {
        viewModel.drafts[draftKey].let { mutableStateOf(TextFieldValue(it, TextRange(it.length))) }
    }
    // Kept with the account's drafts on every change, so closing the thread, quitting or updating never loses it.
    LaunchedEffect(draftKey) { snapshotFlow { draft.text }.collect { viewModel.drafts[channel.id, thread.rootId] = it } }
    // Changed on another device while not edited here: the reply box takes it, cursor at the end, with no typing indicator.
    LaunchedEffect(draftKey) { viewModel.draftsApplied.collect { key -> if (key == draftKey) viewModel.drafts[key].let { draft = TextFieldValue(it, TextRange(it.length)) } } }
    // Leaving the thread saves its edits for the other devices at once.
    DisposableEffect(draftKey) { onDispose { viewModel.flushDraft(draftKey) } }
    var broadcast by rememberSaveable(state.selectedChannel?.id, thread.rootId) { mutableStateOf(false) }
    val pending = state.pendingMessage?.takeIf { it.threadRootId == thread.rootId }
    // DMs are named after the other person, without a channel `#`.
    val direct = state.selectedChannel?.direct == true
    val conversation = "${if (direct) "" else "#"}${state.selectedChannel?.name.orEmpty()}"
    BackHandler { if (edit != null) { if (!edit.saving) viewModel.cancelEditing() } else viewModel.closeThread() }
    // [preview] is the composer's link card; a retry resends the pending reply as it was.
    fun send(preview: LinkPreview? = null) {
        // With nothing typed, Enter retries this thread's unconfirmed reply. A reply sent while another message is
        // on its way follows it; a rejected one waits for Edit or Dismiss.
        if (draft.text.isBlank() && files.isEmpty()) { if (pending?.error != null) viewModel.retryPending(); return }
        if (state.pendingMessage?.rejected == true) return
        Haptics.tap(view)
        // "Also send to channel" applies to one reply, so it resets with the draft.
        val sent = draft.text
        val sentBroadcast = broadcast
        val clear = { draft = TextFieldValue(""); broadcast = false }
        // As in the channel composer: the card shown rides on the pending row; a removed one sends without cards.
        if (viewModel.send(sent, threadRootId = thread.rootId, broadcast = sentBroadcast,
            unchanged = { draft.text == sent && broadcast == sentBroadcast }, accepted = clear,
            suppressEmbeds = preview?.removed(sent) == true, embeds = listOfNotNull(preview?.embed))) clear()
    }
    Box(Modifier.onSizeChanged { swipeWidth = it.width }
        .graphicsLayer { translationX = if (swipeToClose) swipeOffset else 0f }
        .then(modifier).attachmentDrop(canAttach, target, viewModel, dropping)) {
        Column(Modifier.fillMaxSize().background(SurfaceConversation).border(BorderStroke(1.dp, Border))) {
            // Remembered, so a recomposition of this panel doesn't refilter the replies.
            val rows = remember(state.messages, thread.rootId, thread.windowStart, thread.windowEnd) {
                state.messages.filter { it.id == thread.rootId || it.threadRootId == thread.rootId &&
                    (thread.windowStart == null || it.seq.toBigInteger() >= thread.windowStart.toBigInteger()) &&
                    (thread.windowEnd == null || it.seq.toBigInteger() <= thread.windowEnd.toBigInteger()) }
            }
            val dock = remember(thread.rootId) { AttachDock() }
            // As in the channel, replies run on under the composer floating over their end.
            var composerHeight by remember(thread.rootId) { mutableStateOf(0.dp) }
            val density = LocalDensity.current
            Box(Modifier.weight(1f)) {
                Column(Modifier.fillMaxSize().threadBackSwipe(swipeToClose, dragThread, settleThread)) {
                    Row(Modifier.fillMaxWidth().height(53.dp).padding(start = 4.dp, end = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                        LabelTooltip("Back") {
                            IconButton(viewModel::closeThread, Modifier.size(48.dp)) {
                                Icon(painterResource(R.drawable.lucide_chevron_left), if (direct) "Back to conversation" else "Back to channel", Modifier.size(20.dp), tint = TextMuted)
                            }
                        }
                        Text("Thread · $conversation", Modifier.weight(1f).semantics { heading() }, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (state.account != null && thread.subscriptionState != null) {
                            val following = thread.isFollowing
                            LabelTooltip(if (following) "Mute thread" else "Follow thread") {
                                IconButton(
                                    onClick = viewModel::toggleThreadSubscription,
                                    modifier = Modifier.size(44.dp),
                                    enabled = !thread.subscriptionSaving,
                                ) {
                                    Icon(
                                        painterResource(if (following) R.drawable.lucide_bell else R.drawable.lucide_bell_off),
                                        if (following) "Mute thread" else "Follow thread",
                                        Modifier.size(18.dp),
                                        tint = TextMuted,
                                    )
                                }
                            }
                        }
                    }
                    HorizontalDivider(color = Border)
                    thread.error?.let { Text(it, Modifier.padding(12.dp), color = ErrorText); TextButton({ viewModel.loadThread(older = thread.failedOlder, newer = thread.failedNewer) }, shape = MaterialTheme.shapes.small) { Text("Retry") } }
                    if (thread.hasMore) HistoryRow { HistoryButton("Load older replies", !thread.loading) { viewModel.loadThread(older = true) } }
                    val queued = remember(state.queuedMessages, thread.rootId) { state.queuedMessages.filter { it.threadRootId == thread.rootId } }
                    val threadTimelineState = remember(state, rows, pending, queued) {
                        state.copy(messages = rows, pendingMessage = pending, queuedMessages = queued, messagesLoading = false, messagesError = null)
                    }
                    MessageTimeline(threadTimelineState, viewModel, Modifier.weight(1f), inThread = true, overlap = composerHeight) {
                        pending?.error?.let { error ->
                            Text(error, color = ErrorText)
                            if (pending.rejected) Row {
                                TextButton({
                                    viewModel.discardPending(restoreFiles = true)?.let {
                                        draft = TextFieldValue(it, TextRange(it.length)); broadcast = pending.broadcast
                                    }
                                }, enabled = canEditRejectedMessage(draft.text, pending.text), shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Edit") }
                                TextButton({ viewModel.discardPending() }, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Dismiss") }
                            } else TextButton(viewModel::retryPending, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Retry send") }
                        }
                    }
                }
                // Under the replies, these float with the composer, so the list ends above them too.
                // Solid from the field's midline: under the 12dp top padding and half the field.
                Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().composerBackdrop(sink = 34.dp)
                    .onSizeChanged { composerHeight = with(density) { it.height.toDp() } }) {
                    if (thread.hasNewer) HistoryRow { HistoryButton("Load newer replies", !thread.loading) { viewModel.loadThread(newer = true) } }
                    // A failed load shows its error and Retry instead (web).
                    if (!thread.loading && thread.error == null && rows.none { it.threadRootId == thread.rootId })
                        Text(if (state.canParticipate && canSend) "No replies yet. Start the thread." else "No replies yet.", Modifier.padding(18.dp), color = TextMuted)
                    // Its own scope: a keystroke recomposes the composer, not the thread's timeline.
                    // 12dp + the inner composer box's 4dp padding keeps the 16dp bottom inset matching AccountBar.
                    if (state.canParticipate && canSend) Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp, bottom = 12.dp)) { OwnRecomposeScope {
                        var editDraft by remember(edit?.message?.id, edit?.focusKey) { mutableStateOf(draftAtEnd(edit?.let(viewModel::currentComposerEditText).orEmpty())) }
                        val activeDraft = if (edit != null) editDraft else draft
                        val updateActiveDraft: (TextFieldValue) -> Unit = { value ->
                            if (edit != null) { editDraft = value; viewModel.updateComposerEditText(value.text) }
                            else draft = value
                        }
                        if (edit != null) EditDraftBanner(edit, state.blockedIds, state.account?.id ?: state.chatAuthorId, viewModel::cancelEditing, viewModel::reloadComposerEdit, viewModel::removeComposerEditGif)
                        else state.replyTargets[thread.rootId]?.let { ReplyDraft(it, state) { viewModel.cancelReply(thread.rootId) } }
                        state.attachmentErrors[target]?.let { Text(it, Modifier.padding(bottom = 6.dp), color = ErrorText, fontSize = 12.sp) }
                        if (edit?.waitingUploads == true) UploadWaitNotice(editing = true)
                        else if (state.uploadSendTarget == target) UploadWaitNotice()
                        // Signed in, the reply's first link shows its card inside the field, like the channel composer's.
                        val preview = rememberLinkPreview(if (edit == null && state.account != null) draft.text else "", thread.rootId, viewModel::linkPreview)
                        val editValid = edit != null && !edit.saving &&
                            validEditText(editDraft.text, files.size + if (edit.gif != null) 1 else 0) &&
                            files.none { it.error != null }
                        val sendReply = {
                            if (edit != null) {
                                if (editValid) { Haptics.tap(view); viewModel.saveComposerEdit() }
                            } else send(preview)
                        }
                        Box(Modifier.fillMaxWidth().easedHeight()) { DraftAttachmentStrip(files, viewModel::removeDraft, viewModel::retryDraft, edit = viewModel::editDraft, toggleSpoiler = viewModel::toggleDraftSpoiler, download = viewModel::downloadDraft) }
                        // A voice reply goes on its own; the draft text stays, "Also send to" applies to it and resets.
                        // Stopping stages the recording with the reply's files; with "send as soon as I stop" it goes on its own.
                        val sendVoiceReply: (VoiceRecording) -> Unit = {
                            viewModel.sendVoice(it.file, it.durationMs, it.waveform, threadRootId = thread.rootId, broadcast = broadcast)
                            broadcast = false
                        }
                        val recorder = rememberVoiceRecorder(target, rememberVoiceStop(
                            stage = { viewModel.stageVoice(it.file, it.durationMs, it.waveform, target) },
                            send = sendVoiceReply,
                        ),
                            transcribe = viewModel::dictate,
                            insert = { words -> dictateAtSelection(activeDraft, words)?.let { updateActiveDraft(it); true } ?: false },
                            listen = viewModel::liveDictation,
                            onSendDraft = sendReply,
                            onSendVoiceDirect = sendVoiceReply)
                        val voiceBlocked = voiceRecordBlocked(state.pendingMessage != null, stagedVoice = files.any { it.voice })
                        val broadcastChecked = pending?.broadcast ?: broadcast
                        // The label toggles too, as one checkbox control.
                        if (edit == null) Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                            .toggleable(value = broadcastChecked, enabled = pending == null, role = Role.Checkbox, onValueChange = { broadcast = it }),
                            verticalAlignment = Alignment.CenterVertically) {
                            // Padded to the 48dp a checkbox with its own click handler would have.
                            // Material Checkbox animates its stroke and colors; this reply option responds immediately.
                            if (swipeToClose) ThreadBroadcastIndicator(broadcastChecked, enabled = pending == null)
                            else Checkbox(broadcastChecked, onCheckedChange = null, modifier = Modifier.padding(12.dp), enabled = pending == null)
                            Text(buildAnnotatedString {
                                append("Also send to ")
                                withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(conversation) }
                            }, Modifier.weight(1f), fontSize = 12.sp)
                        }
                        VoiceRecordingNotice(recorder)
                        // One transformation per mention source, so typing and presence updates don't refilter the draft.
                        val source = rememberMentionSource(state)
                        val transformation = remember(source) { MentionVisualTransformation(source) }
                        SuggestingComposer(activeDraft, updateActiveDraft, source, thread.rootId, sendReply,
                            focusRequest = state.composerFocusRequest?.takeIf { it.channelId == state.selectedChannel?.id && it.rootId == thread.rootId },
                            focusEnabled = !thread.loading, consumeFocus = viewModel::consumeComposerFocus,
                            editLast = { edit == null && files.isEmpty() && viewModel.editLast(thread.rootId) },
                            onCancel = if (edit != null) ({ if (!edit.saving) viewModel.cancelEditing() }) else null) { field, change ->
                            Box(Modifier.voiceRecordingKeys(recorder)) {
                                if (recorder.showsBar) {
                                    VoiceRecordingBar(recorder, Modifier.fillMaxWidth().padding(4.dp))
                                } else {
                                    val showSend = edit != null || draft.text.isNotBlank() || files.isNotEmpty() || pending?.error != null
                                    Box(Modifier.fillMaxWidth().padding(4.dp)) {
                                        EmojiTextField(activeDraft, change, Modifier.fillMaxWidth().attachmentPaste(canAttach) { viewModel.addAttachments(it, target) }.then(field),
                                            placeholder = { Text(if (edit != null) "Edit message" else "Reply to thread…", maxLines = 1, overflow = TextOverflow.Ellipsis) }, maxLines = 5,
                                            keyboardAttachment = if (canAttach) { uri -> viewModel.addAttachments(listOf(uri), target).singleOrNull() } else null,
                                            visualTransformation = transformation,
                                            // Hidden without Attach files in this channel.
                                            leadingIcon = if (state.channelAllows(Permission.ATTACH_FILES)) { {
                                                AttachButton(attachDisabledReason(state, target), { viewModel.addAttachments(it, target) }, pick = { pickFiles(target, it) },
                                                    drawer = AttachDrawerHost(files, viewModel::removeDraft,
                                                        canSend = if (edit != null) editValid else !thread.loading && state.chatAuthorId != null && state.pendingMessage?.rejected != true, send = sendReply,
                                                        startVoiceNote = if (state.uploadsEnabled && canAttach) { { recorder.startVoiceNote() } } else null), dock = dock)
                                            } } else null,
                                            trailingIcon = {
                                                Row(Modifier.padding(end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                                    // Sent at once as its own reply; when editing, attaches/replaces the edit's GIF.
                                                    EmojiInsertButton(!thread.loading && edit?.saving != true, load = viewModel::klipyPage, mediaAvailable = state.klipy != null && state.channelAllows(Permission.ATTACH_FILES),
                                                        sendMedia = { gif, kind, query ->
                                                            if (edit != null) {
                                                                !edit.saving && viewModel.setComposerEditGif(gif, kind, query).also { if (it) Haptics.tap(view) }
                                                            } else {
                                                                !thread.loading && state.chatAuthorId != null && state.pendingMessage == null &&
                                                                    viewModel.sendGif(gif, kind, query, thread.rootId, broadcast).also { if (it) { broadcast = false; Haptics.tap(view) } }
                                                            }
                                                        }) { emoji -> insertEmojiAtSelection(activeDraft, emoji)?.let(updateActiveDraft) }
                                                    if (edit != null) {
                                                        ComposerSendButton(
                                                            sendReply, Modifier.padding(horizontal = 4.dp).size(34.dp).semantics { contentDescription = "Save changes" },
                                                            enabled = editValid,
                                                            visible = true,
                                                            editing = true,
                                                        )
                                                    } else if (showSend) {
                                                        val canRetryPending = pending != null && !pending.rejected && pending.error != null
                                                        ComposerSendButton(
                                                            {
                                                                if (draft.text.isNotBlank() || files.isNotEmpty()) sendReply()
                                                                else if (canRetryPending) viewModel.retryPending()
                                                            },
                                                            Modifier.padding(horizontal = 4.dp).size(34.dp).semantics { contentDescription = "Send reply" },
                                                            enabled = !thread.loading && state.chatAuthorId != null && state.pendingMessage?.rejected != true && (draft.text.isNotBlank() || files.isNotEmpty() || canRetryPending),
                                                            visible = true,
                                                        )
                                                    } else if (state.uploadsEnabled) {
                                                        VoiceRecordButton(recorder, canAttach, voiceBlocked)
                                                    }
                                                }
                                            },
                                            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences), enabled = !thread.loading && edit?.saving != true, colors = composerFieldColors(floating = true), shape = ComposerShape,
                                            below = preview.embed?.let { embed -> @Composable { ComposerLinkPreview(embed, preview.remove) } })
                                    }
                                }
                            }
                        }
                        DraftCounter(activeDraft.text)
                        if (edit == null && state.pendingMessage?.rejected == true && pending == null) Text("Edit or dismiss the unsent message first.", color = TextMuted)
                    } } else Text(when {
                        state.canParticipate -> sendDenied(state.account)
                        state.selectedDirect?.incoming == true -> "Accept the request to reply."
                        direct -> "You can’t reply in this conversation."
                        else -> "Join the channel to reply."
                    }, Modifier.padding(18.dp), color = TextMuted)
                }
            }
            if (state.canParticipate) AttachDockPanel(dock)
        }
        if (dropping.value && canAttach) {
            val (_, detail) = FileDrop.text(channel.name, channel.direct, files.size)
            FileDropOverlay("Attach to thread", detail)
        }
    }
}

/**
 * Runs [content] in its own recompose scope, so state it reads (such as the composer's draft)
 * recomposes only it and not the caller's inline layout around it.
 */
@Composable private fun OwnRecomposeScope(content: @Composable () -> Unit) = content()

@Composable private fun ChannelConversation(
    state: AppUiState, voice: VoiceState, viewModel: CaperViewModel, show: (Overlay) -> Unit,
    narrow: Boolean, membersVisible: Boolean, toggleMembers: () -> Unit, voicePermissionError: String?,
    dismissVoiceError: () -> Unit, joinVoice: (Channel) -> Unit, pendingVoiceJoin: VoiceJoinIntent?,
    pickFiles: (AttachmentDraftTarget, Boolean) -> Unit,
    browseChannels: () -> Unit, modifier: Modifier = Modifier, openNavigation: () -> Unit,
) {
    val channel = state.selectedChannel
    val view = LocalView.current
    if (channel == null) {
        // Feedback team: the inbox takes the conversation's place.
        // Like a conversation, the inbox swipes back to Browse on phones.
        if (state.feedbackShown) FeedbackInbox(state, viewModel, narrow, openNavigation,
            modifier.fillMaxHeight().browseSwipeRegion(LocalBrowseDrawer.current, enabled = narrow))
        else EmptyChannel(state, narrow, show, openNavigation, browseChannels, viewModel::messageSpaceOwner, viewModel::reportSquishes, modifier)
        return
    }
    // A feedback visit: the normal conversation (with the phone voice strip for a space channel), without a member list,
    // joining or settings; Back returns to the inbox.
    val visit = state.visit
    // Back leaves a visit for the inbox, unless phone Browse is showing (Back closes that first).
    val browse = LocalBrowseDrawer.current
    // Derived, so a sliding drawer doesn't recompose the conversation every frame.
    val browseClosed by remember(browse) { derivedStateOf { browse == null || browse.target == 0f } }
    BackHandler(enabled = visit != null && browseClosed) { viewModel.closeVisit() }
    var draft by rememberSaveable(channel.id, stateSaver = TextFieldValue.Saver) {
        viewModel.drafts[channel.id].let { mutableStateOf(TextFieldValue(it, TextRange(it.length))) }
    }
    // Kept per conversation, so switching channels or DMs and coming back restores it.
    fun updateDraft(value: TextFieldValue) { draft = value; viewModel.drafts[channel.id] = value.text }
    // Changed on another device while not edited here: the composer takes it, cursor at the end, with no typing indicator.
    LaunchedEffect(channel.id) { viewModel.draftsApplied.collect { key -> if (key == channel.id) viewModel.drafts[key].let { draft = TextFieldValue(it, TextRange(it.length)) } } }
    // Leaving the conversation saves its edits for the other devices at once.
    DisposableEffect(channel.id) { onDispose { viewModel.flushDraft(channel.id) } }
    var channelMenuOpen by remember(channel.id) { mutableStateOf(false) }
    var showingPins by remember(channel.id) { mutableStateOf(false) }
    // Closing Pins, however it closes, returns focus to the composer (a reply from it already has).
    var pinsWereShown by remember(channel.id) { mutableStateOf(false) }
    LaunchedEffect(showingPins) { if (pinsWereShown && !showingPins) viewModel.returnFocusToComposer(null); pinsWereShown = showingPins }
    // Switching to Pins must not discard the channel's measured scroll position.
    val timelineState = key(channel.id) { rememberLazyListState() }
    val timelineFollow = rememberSaveable(channel.id, saver = TimelineFollow.Saver) { TimelineFollow() }
    val joined = channel.joined
    // A 1:1 DM (not your notes) offers Block / Unblock; a request does so in its own bar.
    val direct = state.selectedDirect?.takeIf { channel.direct && visit == null && it.peer != null && !it.isSelf(state.account?.id) && !it.incoming }
    val directPeer = direct?.peer
    val directBlocked = direct?.let { it.blocked || (directPeer != null && directPeer.id in state.blockedIds) } == true
    val directAccountId = state.account?.id
    val directCanInvite = directPeer != null && !directBlocked && directAccountId != null &&
        state.spaces.any { space -> space.bits(directAccountId).holds(Permission.CREATE_INVITES) && !space.demo }
    val directCanBlock = direct != null && directPeer != null && (directBlocked || directPeer.canBlock)
    val directHasMenu = directCanInvite || directCanBlock
    var widePeerMenuOpen by remember(channel.id) { mutableStateOf(false) }
    var invitePeerCard by remember(channel.id) { mutableStateOf<MentionCard?>(null) }
    // A group DM offers Group settings and Leave group where a 1:1 DM offers Block.
    val group = state.selectedDirect?.takeIf { channel.direct && visit == null }?.group
    var confirmBlock by remember(channel.id) { mutableStateOf(false) }
    if (confirmBlock && directPeer != null) BlockConfirmDialog(BlockedAccount(directPeer.id, directPeer.username, directPeer.displayName, directPeer.avatarId, directPeer.avatarAsset, directPeer.avatarUrl, directPeer.admin, directPeer.team), viewModel, { confirmBlock = false })
    invitePeerCard?.let { card ->
        key(card.id) {
            MentionCardSheet(
                card,
                { done, failed -> card.username?.let { viewModel.messageMentioned(card.id, it, done, failed) } },
                state = state,
                viewModel = viewModel,
                initialChoosingSpace = true,
            ) { invitePeerCard = null }
        }
    }
    fun openPeerInvite() {
        val peer = directPeer ?: return
        invitePeerCard = MentionCard(peer.id, peer.username, peer.displayName, peer.avatarId, self = false,
            avatarAsset = peer.avatarAsset, avatarUrl = peer.avatarUrl, admin = peer.admin, team = peer.team)
    }
    fun toggleBlock() { if (direct == null || directPeer == null) return; if (directBlocked) viewModel.unblock(directPeer.id) else confirmBlock = true }
    // Files dragged in from another app (split screen, freeform windows, desktop mode, ChromeOS).
    val edit = state.composerEdit?.takeIf { it.message.channelId == channel.id && it.rootId == null }
    val editBlocksAttach = edit?.message?.content?.gif != null
    val canAttach = joined && state.uploadsEnabled && state.chatAuthorId != null && !state.messagesLoading && state.messagesError == null && state.sessionError == null &&
        state.channelAllows(Permission.ATTACH_FILES) && !editBlocksAttach
    val target = AttachmentDraftTarget(channel.id)
    val dropping = remember(target) { mutableStateOf(false) }
    BackHandler(enabled = edit != null) { if (edit?.saving != true) viewModel.cancelEditing() }
    Box(modifier.fillMaxHeight().attachmentDrop(canAttach, target, viewModel, dropping)) {
        Column(Modifier.fillMaxSize().background(SurfaceConversation)) {
            // Web waits a second before announcing a lost connection.
            val live = state.gateway == GatewayStatus.LIVE
            var showConnection by remember(channel.id) { mutableStateOf(false) }
            LaunchedEffect(live, channel.id) { showConnection = false; if (!live) { kotlinx.coroutines.delay(1_000); showConnection = true } }
            // A channel's header carries no voice (the channel list has it); phones' strip under it offers this channel's Join.
            // A DM you can call has Call in its header, and a strip with Join while others are in its call.
            val callable = state.callableDirect?.takeIf { channel.direct && it.id == channel.id }
            val channelVoice = (!channel.direct && joined || callable != null) && BuildConfig.ENABLE_NATIVE_VOICE
            // A visited channel is never in the (demo) space you have open, and a DM never is.
            val demo = visit == null && !channel.direct && state.selectedSpace?.space?.demo == true
            val available = if (channelVoice) state.voiceAvailable(channel) else null
            // Phones compose Browse only while it shows, so the conversation asks for availability too.
            if (channelVoice) LaunchedEffect(channel.id, demo, state.account?.id, available) {
                if (available == null) viewModel.checkVoiceAvailability(channel)
            }
            val activeChannel = voice.channelId.takeIf { voice.phase != VoiceState.Phase.IDLE && voice.phase != VoiceState.Phase.FAILED }
            val activeHere = activeChannel == channel.id
            val voicePeople = when {
                !channelVoice -> emptyList()
                activeHere -> voice.participants
                else -> state.voiceRosters[voiceRootKey(demo, channel.id)].orEmpty()
            }
            // Phones: who is here, under the name (web's "N members · M in voice").
            val memberCount = state.selectedSpace?.members?.size?.takeIf { !channel.direct && joined && !demo && visit == null }
            val subtitle = if (channel.direct) voicePeople.size.takeIf { it > 0 }?.let { "$it in call" }.orEmpty() else headerSubtitle(memberCount, voicePeople.size)
            val title = when {
                visit != null -> visitTitle(visit).ifEmpty { "Feedback" }
                channel.direct -> channel.name
                else -> "# ${channel.name}"
            }
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                val headerWidth = maxWidth
                // On phones Back's arrow, not its 48dp touch target, lines up with the messages' 18dp inset.
                Row(Modifier.fillMaxWidth().height(53.dp).padding(start = if (narrow) 4.dp else 18.dp, end = if (narrow) 8.dp else 18.dp)
                    .browseSwipeRegion(LocalBrowseDrawer.current, enabled = narrow && !membersVisible && !channelMenuOpen)
                    .browseSwipeRegion(LocalMembersDrawer.current, enabled = narrow && !channelMenuOpen && !channel.direct && joined && visit == null),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (visit != null) LabelTooltip("Back") {
                        IconButton(viewModel::closeVisit, Modifier.size(48.dp)) {
                            Icon(painterResource(R.drawable.lucide_arrow_right), "Back to Feedback", Modifier.size(20.dp).graphicsLayer { rotationZ = 180f }, tint = TextMuted)
                        }
                    } else if (narrow) LabelTooltip("Back") {
                        IconButton(openNavigation, Modifier.size(48.dp)) {
                            Icon(painterResource(R.drawable.lucide_arrow_right), "Back to Browse", Modifier.size(20.dp).graphicsLayer { rotationZ = 180f }, tint = TextMuted)
                        }
                    }
                    if (group != null) GroupAvatar(group, state.account?.id, 28.dp, ring = SurfaceConversation)
                    else if (visit == null && channel.direct) state.selectedDirect?.peer?.let { peer ->
                        Avatar(peer.displayName, 28.dp, avatarId = peer.avatarId, avatarAsset = peer.avatarAsset, avatarUrl = peer.avatarUrl)
                    }
                    // Phones: the name opens the conversation's menu, as in Slack; Pins, Members and Block move there.
                    if (narrow) Column(Modifier.weight(1f).heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                        .background(if (channelMenuOpen) Surface else Color.Transparent)
                        .clickable(role = Role.Button) { channelMenuOpen = true }
                        .semantics(mergeDescendants = true) { contentDescription = "${if (channel.direct) "" else "#"}${channel.name} options" }
                        .padding(horizontal = 8.dp, vertical = 2.dp), verticalArrangement = Arrangement.Center) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(title, Modifier.weight(1f, fill = false), color = Text, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(16.dp), tint = TextMuted)
                        }
                        if (subtitle.isNotEmpty()) Text(subtitle, color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    } else if (directHasMenu) Box(Modifier.weight(1f)) {
                        Row(
                            Modifier.heightIn(min = 36.dp).clip(MaterialTheme.shapes.small)
                                .background(if (widePeerMenuOpen) Surface else Color.Transparent)
                                .clickable(role = Role.Button) { widePeerMenuOpen = true }
                                .semantics(mergeDescendants = true) { contentDescription = "${channel.name} options" }
                                .padding(horizontal = 8.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(title, Modifier.weight(1f, fill = false), color = Text, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(16.dp), tint = TextMuted)
                        }
                        DropdownMenu(widePeerMenuOpen, { widePeerMenuOpen = false }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                            if (directCanInvite) DropdownMenuItem(
                                text = { Text("Invite to space", fontSize = 14.sp) },
                                leadingIcon = { MenuItemIcon(R.drawable.lucide_user_plus) },
                                onClick = { widePeerMenuOpen = false; openPeerInvite() },
                            )
                            if (directCanBlock) DropdownMenuItem(
                                text = { Text(if (directBlocked) "Unblock" else "Block", fontSize = 14.sp, color = if (directBlocked) Text else ErrorText) },
                                leadingIcon = { MenuItemIcon(R.drawable.lucide_ban, if (directBlocked) null else ErrorText) },
                                onClick = { widePeerMenuOpen = false; toggleBlock() },
                            )
                        }
                    } else Text(title, Modifier.weight(1f), fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (callable != null && channelVoice) DirectCallButton(channel.name, activeHere,
                        voiceJoinAction(state, voice, pendingVoiceJoin, channel), othersInCall = voicePeople.isNotEmpty() && !activeHere) { joinVoice(channel) }
                    if (state.account != null && visit == null) LabelTooltip("Search") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ viewModel.keyboardSheet.value = KeyboardSheet.SEARCH }, Modifier.size(48.dp), interactionSource = interactions) {
                            Icon(painterResource(R.drawable.lucide_search), "Search", Modifier.size(20.dp).iconMotion(IconMotion.Search, interactions), tint = TextMuted)
                        }
                    }
                    if (!narrow) LabelTooltip("Pins") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ showingPins = !showingPins }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_pin), "Pins", Modifier.size(20.dp).iconMotion(IconMotion.Pin, interactions), tint = TextMuted) }
                    }
                    // Web's wide header: Group settings right of Pins (Leave group is in the settings and the row's options).
                    if (!narrow && group != null) LabelTooltip("Group settings") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ show(Overlay.GroupSettings(channel.id)) }, Modifier.size(48.dp), interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_users), "Group settings", Modifier.size(20.dp).iconMotion(IconMotion.Members, interactions), tint = TextMuted) }
                    }
                    // Right of Pins and the same size, as on web.
                    if (!narrow && !channel.direct && joined && visit == null) LabelTooltip(if (membersVisible) "Hide member list" else "Show member list") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton(toggleMembers, Modifier.size(48.dp), interactionSource = interactions) {
                            Icon(painterResource(R.drawable.lucide_users), if (membersVisible) "Hide member list" else "Show member list",
                                Modifier.size(20.dp).iconMotion(IconMotion.Members, interactions), tint = if (membersVisible) Text else TextMuted)
                        }
                    }
                    if (!channel.direct && !joined) Button({ viewModel.joinChannel(channel) }, enabled = !state.busy, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Join channel") }
                    if (!live && showConnection) Text(if (state.gateway == GatewayStatus.ERROR || state.messagesError != null) "Offline" else "Connecting…", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                }
                // Web's title menu spans the header, inset 8dp, under it.
                if (narrow) DropdownMenu(channelMenuOpen, { channelMenuOpen = false }, Modifier.width(headerWidth - 16.dp), offset = DpOffset(8.dp, 0.dp),
                    containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                    if (state.account != null && visit == null) DropdownMenuItem(
                        text = { Text("Search", fontSize = 14.sp) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_search) },
                        onClick = { channelMenuOpen = false; viewModel.keyboardSheet.value = KeyboardSheet.SEARCH },
                    )
                    DropdownMenuItem(
                        text = { Text("Pins", fontSize = 14.sp) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_pin) },
                        onClick = { channelMenuOpen = false; showingPins = true },
                    )
                    if (!channel.direct && joined && visit == null) DropdownMenuItem(
                        text = { Text(if (membersVisible) "Hide members" else "Members", fontSize = 14.sp) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_users) },
                        trailingIcon = if (memberCount != null) { { Text("$memberCount", color = TextMuted, fontSize = 13.sp, style = TabularNumbers) } } else null,
                        onClick = { channelMenuOpen = false; toggleMembers() },
                    )
                    // A 1:1 DM keeps Block / Unblock here on phones.
                    if (group != null) {
                        DropdownMenuItem(
                            text = { Text("Group settings", fontSize = 14.sp) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_users) },
                            onClick = { channelMenuOpen = false; show(Overlay.GroupSettings(channel.id)) },
                        )
                        DropdownMenuItem(
                            text = { Text("Leave group", fontSize = 14.sp) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_log_out) },
                            onClick = { channelMenuOpen = false; show(Overlay.LeaveGroup(channel.id)) },
                        )
                    }
                    if (directCanInvite) DropdownMenuItem(
                        text = { Text("Invite to space", fontSize = 14.sp) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_user_plus) },
                        onClick = { channelMenuOpen = false; openPeerInvite() },
                    )
                    if (directCanBlock) DropdownMenuItem(
                        text = { Text(if (directBlocked) "Unblock" else "Block", fontSize = 14.sp, color = if (directBlocked) Text else ErrorText) },
                        leadingIcon = { MenuItemIcon(R.drawable.lucide_ban, if (directBlocked) null else ErrorText) },
                        onClick = { channelMenuOpen = false; toggleBlock() },
                    )
                }
            }
            HorizontalDivider(color = Border)
            // Phones: a slim strip under the header shows your call (tapping it opens Browse, where the call card is),
            // or, out of a call, who is talking here with Join.
            if (narrow) {
                val stripSwipe = Modifier.browseSwipeRegion(LocalBrowseDrawer.current, enabled = !membersVisible && !channelMenuOpen)
                if (inVoice(voice)) VoiceCallStrip(voice, state.account, callSessionStartedAt(state, voice), openNavigation, stripSwipe)
                else if (voicePeople.isNotEmpty()) VoiceJoinStrip(channel.name, voicePeople, voiceJoinAction(state, voice, pendingVoiceJoin, channel),
                    { joinVoice(channel) }, { viewModel.prepareVoiceJoin(channel) }, stripSwipe,
                    label = if (channel.direct) "${voicePeople.size} in call" else "${voicePeople.size} talking",
                    sessionStartedAt = state.voiceSessionStartedAt[voiceRootKey(demo, channel.id)])
            } else if (callable != null && voicePeople.isNotEmpty() && !activeHere) {
                // Wider layouts have no row for a DM's call: its Join strip shows here too (in another call, it offers Switch).
                VoiceJoinStrip(channel.name, voicePeople, voiceJoinAction(state, voice, pendingVoiceJoin, channel),
                    { joinVoice(channel) }, { viewModel.prepareVoiceJoin(channel) }, label = "${voicePeople.size} in call",
                    sessionStartedAt = state.voiceSessionStartedAt[voiceRootKey(demo, channel.id)])
            }
            // Shares show above the call's own channel; leaving it stops watching.
            // Watching needs the call's video setup, which comes with its share settings.
            if (activeHere && voice.phase == VoiceState.Phase.CONNECTED && voice.screenShareSettings != null &&
                (voice.sharers().isNotEmpty() || voice.screenShareNotice != null))
                ScreenShares(voice, state.account)
            if (!joined) Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text("Preview", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                Text(buildAnnotatedString {
                    append("Join ")
                    withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append("#${channel.name}") }
                    append(" to interact with people here")
                }, color = TextMuted, fontSize = 12.sp)
            }
            state.refreshError?.let { error ->
                Surface(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 8.dp), color = Surface, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                    Row(Modifier.padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(error, Modifier.weight(1f), color = ErrorText, fontSize = 12.sp)
                        TextButton(viewModel::retryMessages, shape = MaterialTheme.shapes.small) { Text("Retry", color = Text, fontSize = 12.sp) }
                    }
                }
            }
            // Web shows a pending message's status inline, under the message itself.
            val channelPending = state.pendingMessage?.takeIf { it.threadRootId == null }
            if (showingPins) Dialog(onDismissRequest = { showingPins = false }) {
                Surface(Modifier.swipeCancelsPresses(), shape = DialogShape, color = SurfaceConversation, border = BorderStroke(1.dp, Border)) {
                    Column(Modifier.heightIn(max = 560.dp)) {
                        Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("Pins", Modifier.weight(1f).semantics { heading() }, fontWeight = FontWeight.Bold)
                            TextButton({ showingPins = false }, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Close") }
                        }
                        HorizontalDivider(color = Border)
                        PinnedMessages(state, viewModel, Modifier.weight(1f, fill = false)) { showingPins = false }
                    }
                }
            }
            val request = state.selectedDirect?.takeIf { channel.direct && it.incoming }
            val dock = remember(channel.id) { AttachDock() }
            // The conversation runs on under the composer, which floats over its end on a fading backdrop; the
            // timeline reserves the composer's measured height (web's useComposerOverlap).
            var composerHeight by remember(channel.id) { mutableStateOf(0.dp) }
            val density = LocalDensity.current
            Box(Modifier.weight(1f)) {
                val soloInvite: (() -> Unit)? = if (
                    !channel.direct &&
                    visit == null &&
                    state.selectedSpace?.let { !it.space.demo && (it.memberCount ?: it.members.size) <= 1 } == true &&
                    state.spaceBits.holds(Permission.CREATE_INVITES)
                ) ({ show(Overlay.InvitePeople(channel.id)) }) else null
                MessageTimeline(state, viewModel, Modifier.fillMaxSize().browseSwipeRegion(LocalBrowseDrawer.current, enabled = narrow && !membersVisible && !channelMenuOpen)
                    // A left swipe opens the member list, as a right one opens Browse.
                    .browseSwipeRegion(LocalMembersDrawer.current, enabled = narrow && !membersVisible && !channelMenuOpen && !channel.direct && joined && visit == null),
                    listState = timelineState, follow = timelineFollow, overlap = composerHeight, onInvitePeople = soloInvite) {
                    channelPending?.error?.let { pending ->
                        val editable = canEditRejectedMessage(draft.text, channelPending.text)
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(if (channelPending.uploadFailed) pending else if (channelPending.rejected) "Not sent. $pending" else "May not have sent. $pending", Modifier.weight(1f), color = ErrorText, fontSize = 11.sp)
                            TextButton({
                                if (channelPending.rejected) {
                                    if (editable) viewModel.discardPending(restoreFiles = true)?.let { updateDraft(TextFieldValue(it, TextRange(it.length))) }
                                } else viewModel.retryPending()
                            }, Modifier.semantics { if (channelPending.rejected && !editable) stateDescription = "Clear your current draft to edit this message." },
                                enabled = !channelPending.rejected || editable, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) {
                                Text(if (channelPending.uploadFailed) "Retry" else if (channelPending.rejected) "Edit" else "Retry send")
                            }
                            if (channelPending.rejected) TextButton({ viewModel.discardPending() }, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Dismiss") }
                        }
                        if (channelPending.rejected && !editable)
                            Text("Clear your current draft to edit this message.", color = TextMuted, fontSize = 10.sp)
                    }
                }
                // Solid from the field's midline: under the 16dp typing line and half the field.
                Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().composerBackdrop(sink = 38.dp)
                    .onSizeChanged { composerHeight = with(density) { it.height.toDp() } }) {
                    // Phones show the conversation alone, so voice errors from the dock (behind Browse) come with it, above the composer.
                    (voicePermissionError ?: voice.error)?.takeIf { narrow }?.let { error -> VoiceErrorBanner(error, dismissVoiceError) }
                    // An incoming request is read-only until you answer it; a blocked DM offers Unblock instead.
                    if (joined && request != null) RequestBar(request, viewModel) { if (narrow) openNavigation() }
                    else if (joined && direct?.blocked == true) BlockedDirectNotice(direct, viewModel)
                    // Keep the composer inset from the panel edge: the typing line's 16dp
                    // above the field matches the 16dp below it (and the account bar's bottom inset). Drawn before a voice error
                    // above it, so the typing row's backdrop, easing in over the 12dp above the row, passes under the banner.
                    // Without Send messages the composer is a muted line (docs/media.md "Space permissions").
                    else if (joined && !state.channelAllows(Permission.SEND_MESSAGES)) Text(sendDenied(state.account),
                        Modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, top = 12.dp, bottom = 20.dp), color = TextMuted, fontSize = 13.sp)
                    // 12dp + the inner composer box's 4dp padding keeps the 16dp bottom inset matching AccountBar.
                    else if (joined) Column(Modifier.zIndex(-1f).padding(start = 18.dp, end = 18.dp, bottom = 12.dp)) { OwnRecomposeScope {
                        var editDraft by remember(edit?.message?.id, edit?.focusKey) { mutableStateOf(draftAtEnd(edit?.let(viewModel::currentComposerEditText).orEmpty())) }
                        val activeDraft = if (edit != null) editDraft else draft
                        val updateActiveDraft: (TextFieldValue) -> Unit = { value ->
                            if (edit != null) {
                                editDraft = value
                                viewModel.updateComposerEditText(value.text)
                            } else {
                                // Typing follows the text, not caret moves or selections.
                                val edited = value.text != draft.text
                                updateDraft(value); viewModel.reportActivity()
                                if (edited) viewModel.setTyping(value.text.isNotBlank())
                            }
                        }
                        TypingIndicatorSlot(viewModel, bleed = 18.dp)
                        if (direct?.outgoing == true) OutgoingRequestNotice(direct)
                        // This conversation's pending and failed scheduled messages, above the composer, listed under their bar.
                        val scheduled by viewModel.scheduledMessages.collectAsStateWithLifecycle()
                        val scheduledHere = remember(scheduled.items, channel.id) { scheduled.items.filter { it.channelId == channel.id } }
                        if (edit == null && scheduledHere.isNotEmpty()) key(channel.id) { ScheduledBar(scheduledHere, scheduled, viewModel) }
                        scheduled.error?.let { error ->
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(error, Modifier.weight(1f), color = ErrorText, fontSize = 12.sp)
                                TextButton(viewModel::dismissScheduledError, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Dismiss", fontSize = 12.sp) }
                            }
                        }
                        if (edit != null) EditDraftBanner(edit, state.blockedIds, state.account?.id ?: state.chatAuthorId, viewModel::cancelEditing, viewModel::reloadComposerEdit, viewModel::removeComposerEditGif)
                        else state.replyTargets["channel"]?.let { ReplyDraft(it, state) { viewModel.cancelReply() } }
                        state.pendingMessage?.takeIf { it.error != null && it.threadRootId != state.thread?.rootId }?.let { pending ->
                            pending.threadRootId?.let { root ->
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(if (pending.rejected) "A thread reply wasn’t sent." else "A thread reply may not have sent.", Modifier.weight(1f), color = ErrorText, fontSize = 12.sp)
                                    TextButton({ viewModel.openThread(root) }, shape = MaterialTheme.shapes.small) { Text("Review reply") }
                                }
                            }
                        }
                        state.sessionError?.let { error ->
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(error, Modifier.weight(1f), color = ErrorText, fontSize = 12.sp)
                                TextButton(viewModel::retrySession, shape = MaterialTheme.shapes.small) { Text("Reconnect", fontSize = 12.sp) }
                            }
                        }
                        state.attachmentError?.let { error -> Text(error, Modifier.padding(bottom = 6.dp), color = ErrorText, fontSize = 12.sp) }
                        if (edit?.waitingUploads == true) UploadWaitNotice(editing = true)
                        else if (state.uploadSendTarget == AttachmentDraftTarget(channel.id)) UploadWaitNotice()
                        // Signed in, the draft's first link shows the card it will get inside the field, with × to send it without one.
                        val preview = rememberLinkPreview(if (edit == null && state.account != null) draft.text else "", channel.id, viewModel::linkPreview)
                        Box(Modifier.fillMaxWidth().easedHeight()) { DraftAttachmentStrip(state.drafts, viewModel::removeDraft, viewModel::retryDraft, edit = viewModel::editDraft, toggleSpoiler = viewModel::toggleDraftSpoiler, download = viewModel::downloadDraft) }
                        // A voice message goes on its own: the draft text and files stay in the composer.
                        // Stopping stages the recording with the draft's files; with "send as soon as I stop" it goes on its own.
                        val sendVoiceChannel: (VoiceRecording) -> Unit = { viewModel.sendVoice(it.file, it.durationMs, it.waveform) }
                        val recorder = rememberVoiceRecorder(target, rememberVoiceStop(
                            stage = { viewModel.stageVoice(it.file, it.durationMs, it.waveform, target) },
                            send = sendVoiceChannel,
                        ),
                            transcribe = viewModel::dictate,
                            insert = { words -> dictateAtSelection(activeDraft, words)?.let { updateActiveDraft(it); true } ?: false },
                            listen = viewModel::liveDictation,
                            onSendVoiceDirect = sendVoiceChannel)
                        val voiceBlocked = voiceRecordBlocked(state.pendingMessage != null, stagedVoice = state.drafts.any { it.voice })
                        VoiceRecordingNotice(recorder)
                        val hasContent = draft.text.isNotBlank() || state.drafts.isNotEmpty()
                        val editValid = edit != null && !edit.saving &&
                            validEditText(editDraft.text, state.drafts.size + if (edit.gif != null) 1 else 0) &&
                            state.drafts.none { it.error != null }
                        fun sendDraft() {
                            // A message sent while another is on its way follows it; behind a rejected one it waits.
                            if (hasContent && state.pendingMessage?.rejected != true) {
                                Haptics.tap(view)
                                val sent = draft.text
                                viewModel.setTyping(false)
                                val clear = { updateDraft(TextFieldValue("")) }
                                // The card shown for this draft rides on the pending row, so it already has its final height.
                                val card = preview.embed?.takeIf { sent == draft.text }
                                if (viewModel.send(sent, unchanged = { draft.text == sent }, accepted = clear, suppressEmbeds = preview.removed(sent), embeds = listOfNotNull(card))) clear()
                            }
                        }
                        // Schedule message lives inside `+ → Schedule` and hold-to-schedule on Send.
                        val showSchedule = edit == null && state.account != null && state.chatAuthorId != null &&
                            state.pendingMessage?.rejected != true && state.drafts.none { it.voice }
                        val canSchedule = showSchedule && hasContent && !scheduled.scheduling
                        var scheduleOpen by remember(channel.id) { mutableStateOf(false) }
                        fun scheduleDraft(at: java.time.Instant, zone: String) {
                            val sent = draft.text
                            val scheduling = viewModel.scheduleDraft(sent, at, zone, suppressEmbeds = preview.removed(sent)) {
                                // Typed on meanwhile: that text stays.
                                if (draft.text == sent) { viewModel.setTyping(false); updateDraft(TextFieldValue("")) }
                            }
                            if (scheduling) Haptics.tap(view)
                        }
                        if (edit == null && scheduleOpen) {
                            ScheduleDialog(channel.id, viewModel, { scheduleOpen = false }, ::scheduleDraft)
                        }
                        fun submit() {
                            if (edit != null) {
                                if (editValid) { Haptics.tap(view); viewModel.saveComposerEdit() }
                                return
                            }
                            val pending = state.pendingMessage
                            // Web: Enter with nothing typed retries an unconfirmed send; a rejected one waits for Edit or Dismiss.
                            if (state.chatAuthorId != null) {
                                if (hasContent) sendDraft()
                                else if (pending != null && pending.threadRootId == null && !pending.rejected && pending.error != null) viewModel.retryPending()
                            }
                        }
                        recorder.onSendDraft = ::submit
                        // One transformation per mention source, so typing and presence updates don't refilter the draft.
                        val source = rememberMentionSource(state)
                        val transformation = remember(source) { MentionVisualTransformation(source) }
                        SuggestingComposer(activeDraft, updateActiveDraft, source, channel.id, ::submit,
                            focusRequest = state.composerFocusRequest?.takeIf { it.channelId == channel.id && it.rootId == null && state.thread == null },
                            consumeFocus = viewModel::consumeComposerFocus,
                            editLast = { edit == null && state.drafts.isEmpty() && viewModel.editLast(null) },
                            onCancel = if (edit != null) ({ if (!edit.saving) viewModel.cancelEditing() }) else null) { field, change ->
                            Box(Modifier.voiceRecordingKeys(recorder)) {
                                if (recorder.showsBar) {
                                    VoiceRecordingBar(recorder, Modifier.fillMaxWidth().padding(4.dp))
                                } else {
                                    val showSend = edit != null || hasContent || state.pendingMessage?.takeIf { it.threadRootId == null }?.error != null
                                    Box(Modifier.fillMaxWidth().padding(4.dp)) {
                                        EmojiTextField(
                                            activeDraft, change, modifier = Modifier.fillMaxWidth().attachmentPaste(canAttach) { viewModel.addAttachments(it, target) }.then(field),
                                            keyboardAttachment = if (canAttach) { uri -> viewModel.addAttachments(listOf(uri), target).singleOrNull() } else null,
                                            // One line: a long channel or DM name would otherwise wrap and grow the empty field.
                                            placeholder = { Text(if (edit != null) "Edit message" else if (channel.direct) "Message ${channel.name}" else "Message #${channel.name}", maxLines = 1, overflow = TextOverflow.Ellipsis) }, maxLines = 6,
                                            visualTransformation = transformation,
                                            // Hidden without Attach files in this channel.
                                            leadingIcon = if (state.channelAllows(Permission.ATTACH_FILES)) { {
                                                AttachButton(attachDisabledReason(state), { viewModel.addAttachments(it, target) }, pick = { pickFiles(target, it) },
                                                    drawer = AttachDrawerHost(state.drafts, viewModel::removeDraft,
                                                        canSend = if (edit != null) editValid else hasContent && state.pendingMessage?.rejected != true && state.chatAuthorId != null,
                                                        send = if (edit != null) ::submit else ::sendDraft,
                                                        startVoiceNote = if (state.uploadsEnabled && canAttach) { { recorder.startVoiceNote() } } else null,
                                                        schedule = if (showSchedule) { { scheduleOpen = true } } else null,
                                                        canSchedule = canSchedule), dock = dock)
                                            } } else null,
                                            // The `:name:` shortcut still works; this is the visible way in.
                                            trailingIcon = {
                                                Row(Modifier.padding(end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                                    // Sent at once as its own message; when editing, attaches/replaces the edit's GIF.
                                                    EmojiInsertButton(!state.messagesLoading && state.messagesError == null && edit?.saving != true,
                                                        load = viewModel::klipyPage, mediaAvailable = state.klipy != null && state.channelAllows(Permission.ATTACH_FILES),
                                                        sendMedia = { gif, kind, query ->
                                                            if (edit != null) {
                                                                !edit.saving && viewModel.setComposerEditGif(gif, kind, query).also { if (it) Haptics.tap(view) }
                                                            } else {
                                                                !state.messagesLoading && state.messagesError == null && state.pendingMessage == null && state.chatAuthorId != null && viewModel.sendGif(gif, kind, query).also { if (it) Haptics.tap(view) }
                                                            }
                                                        }) { emoji ->
                                                        insertEmojiAtSelection(activeDraft, emoji)?.let(updateActiveDraft)
                                                    }
                                                    if (edit != null) {
                                                        ComposerSendButton(
                                                            ::submit,
                                                            Modifier.padding(horizontal = 4.dp).size(34.dp).semantics { contentDescription = "Save changes" },
                                                            enabled = editValid,
                                                            visible = true,
                                                            editing = true,
                                                        )
                                                    } else if (showSend) {
                                                        val canRetryPending = state.pendingMessage?.let { it.threadRootId == null && !it.rejected && it.error != null } == true
                                                        ComposerSendButton(
                                                            ::submit,
                                                            Modifier.padding(horizontal = 4.dp).size(34.dp).semantics { contentDescription = "Send" },
                                                            enabled = (hasContent || canRetryPending) && state.pendingMessage?.rejected != true && state.chatAuthorId != null,
                                                            visible = true,
                                                            onLongClick = if (canSchedule) { { Haptics.tap(view); scheduleOpen = true } } else null,
                                                        )
                                                    } else if (state.uploadsEnabled) {
                                                        // Wherever files can be sent: hidden when uploads are unavailable.
                                                        VoiceRecordButton(recorder, canAttach, voiceBlocked)
                                                    }
                                                }
                                            },
                                            enabled = !state.messagesLoading && state.messagesError == null && edit?.saving != true,
                                            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                                            colors = composerFieldColors(floating = true),
                                            shape = ComposerShape,
                                            below = preview.embed?.let { embed -> @Composable { ComposerLinkPreview(embed, preview.remove) } },
                                        )
                                    }
                                }
                            }
                        }
                        DraftCounter(activeDraft.text)
                    } }
                }
            }
            if (joined && request == null && direct?.blocked != true) AttachDockPanel(dock)
        }
        if (dropping.value && canAttach) {
            val (title, detail) = FileDrop.text(channel.name, channel.direct, state.drafts.size)
            FileDropOverlay(title, detail)
        }
    }
}

/**
 * A composer's `:` emoji / `@` mention popup above [content]'s field; the tokens never overlap, so both share it.
 * While it is open Up/Down move, Enter or Tab inserts and Escape dismisses; otherwise a hardware Enter without
 * Shift sends (Shift+Enter keeps the newline). The on-screen keyboard's Enter types a newline; its send button sends.
 */
@Composable internal fun SuggestingComposer(
    draft: TextFieldValue, onDraft: (TextFieldValue) -> Unit, mentions: MentionSource, scope: Any?, send: () -> Unit,
    focusRequest: chat.caper.android.model.ComposerFocusRequest? = null,
    focusEnabled: Boolean = true, consumeFocus: (String) -> Unit = {},
    /** A bare hardware Up in an empty field: opens your newest message to edit, if any (true consumes it). */
    editLast: () -> Boolean = { false },
    /** Hardware Escape when no suggestion popup is open (e.g. cancelling an inline message edit). */
    onCancel: (() -> Unit)? = null,
    content: @Composable (field: Modifier, change: (TextFieldValue) -> Unit) -> Unit,
) {
    val context = LocalContext.current
    val view = androidx.compose.ui.platform.LocalView.current
    val keyboard = LocalSoftwareKeyboardController.current
    val requester = remember(scope) { androidx.compose.ui.focus.FocusRequester() }
    // Whether you're moving through the app with keys rather than touch. A connected keyboard alone
    // isn't enough: emulators and phones with one paired still report it while you tap.
    val inputModes = androidx.compose.ui.platform.LocalInputModeManager.current
    val latestDraft by rememberUpdatedState(draft)
    val windowInfo = androidx.compose.ui.platform.LocalWindowInfo.current
    LaunchedEffect(focusRequest, focusEnabled) {
        val request = focusRequest ?: return@LaunchedEffect
        if (!focusEnabled) return@LaunchedEffect
        // A return of focus is for keyboard users; on touch it would raise the keyboard unasked.
        if (request.keyboardOnly && request.typed.isEmpty() && inputModes.inputMode != androidx.compose.ui.input.InputMode.Keyboard) { consumeFocus(request.id); return@LaunchedEffect }
        // Modal sheets own the window until disposed. Wait for the destination's
        // window and mounted/enabled field, not an arbitrary animation delay.
        if (!windowInfo.isWindowFocused) {
            snapshotFlow { windowInfo.isWindowFocused }.first { it }
        }
        withFrameNanos { }
        if (requester.requestFocus()) {
            withFrameNanos { }
            if (!request.keyboardOnly) keyboard?.show()
            if (request.typed.isNotEmpty()) {
                val current = latestDraft
                val start = minOf(current.selection.min, current.text.length)
                val end = minOf(current.selection.max, current.text.length)
                onDraft(TextFieldValue(current.text.replaceRange(start, end, request.typed), TextRange(start + request.typed.length)))
            }
            consumeFocus(request.id)
        }
    }
    val catalog by produceState(initialValue = EmojiArtwork.catalogIfLoaded()) {
        if (value == null) value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            EmojiArtwork.catalog(context)
        }
    }
    var dismissedAt by remember(scope) { mutableStateOf<TextFieldValue?>(null) }
    var focused by remember(scope) { mutableStateOf(false) }
    val token = remember(draft) { emojiToken(draft) }
    val mention = remember(draft, token) { if (token == null) mentionToken(draft) else null }
    val open = focused && draft != dismissedAt
    val emojiRows = remember(open, token?.query, catalog) {
        val loaded = catalog
        if (open && token != null && loaded != null) emojiSuggestions(loaded, token.query) else emptyList()
    }
    val mentionRows = remember(open, mention?.query, mentions) {
        if (open && mention != null) mentionSuggestions(mentions, mention.query) else emptyList()
    }
    val count = emojiRows.size + mentionRows.size
    var selected by remember(scope) { mutableIntStateOf(0) }
    LaunchedEffect(token, mention) { selected = 0 }
    val list = rememberLazyListState()
    LaunchedEffect(selected, token, mention) {
        if (count > 0) list.animateScrollToItem(selected.coerceAtMost(count - 1))
    }
    fun accept(next: TextFieldValue?) { next?.let { dismissedAt = null; onDraft(it) } }
    fun choose(index: Int): Boolean {
        emojiToken(draft)?.let { current ->
            val entry = emojiRows.getOrNull(index) ?: return false
            accept(insertEmoji(draft, current, entry.emoji))
            return true
        }
        val current = mentionToken(draft) ?: return false
        val candidate = mentionRows.getOrNull(index) ?: return false
        accept(insertMention(draft, current, candidate.username))
        return true
    }
    if (count > 0) Surface(
        Modifier.entrance(MOTION_FAST, dy = 4.dp)
            .then(if (mentionRows.isEmpty()) Modifier.widthIn(max = 260.dp) else Modifier)
            .fillMaxWidth().padding(bottom = 6.dp), color = SurfaceRaised,
        shape = PopoverShape, border = BorderStroke(1.dp, Border),
    ) {
        LazyColumn(Modifier.heightIn(max = 192.dp).padding(vertical = 4.dp), state = list) {
            itemsIndexed(emojiRows, key = { _, entry -> entry.id }) { index, entry ->
                SuggestionRow(index == selected, "Insert emoji ${emojiShortcodeLabel(entry.name)}", { selected = index; choose(index) }) {
                    EmojiImage(entry.emoji, null, Modifier.size(28.dp))
                    Text(emojiShortcodeLabel(entry.name), color = if (index == selected) Text else TextMuted, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            itemsIndexed(mentionRows, key = { _, candidate -> "@${candidate.username}" }) { index, candidate ->
                MentionSuggestionRow(candidate, index == selected) { selected = index; choose(index) }
            }
        }
    }
    content(
        Modifier.focusRequester(requester).onFocusChanged { focused = it.isFocused }.onPreviewKeyEvent { event ->
            val enter = event.key == Key.Enter || event.key == Key.NumPadEnter
            if (event.type != KeyEventType.KeyDown) false
            // A hardware Enter outside IME composition sends; the text field never sees it. An on-screen
            // keyboard that reports Enter as a key event types a newline instead, as its Gboard counterpart does.
            else if (count == 0) when {
                enter -> (!event.isShiftPressed && draft.composition == null &&
                    event.nativeKeyEvent.flags and android.view.KeyEvent.FLAG_SOFT_KEYBOARD == 0).also { if (it) send() }
                // As in Discord and Slack; with suggestions open, Up moves through them instead.
                event.key == Key.DirectionUp -> !event.isShiftPressed && !event.isAltPressed && !event.isCtrlPressed && !event.isMetaPressed &&
                    draft.composition == null && draft.text.isEmpty() && editLast()
                event.key == Key.Escape && onCancel != null -> { onCancel(); true }
                else -> false
            }
            else when (event.key) {
                Key.DirectionDown -> { selected = (selected + 1) % count; true }
                Key.DirectionUp -> { selected = (selected - 1 + count) % count; true }
                Key.Enter, Key.NumPadEnter, Key.Tab -> if (event.isShiftPressed) false else choose(selected.coerceAtMost(count - 1))
                Key.Escape -> { dismissedAt = draft; true }
                else -> false
            }
        },
        { value ->
            val limited = if (value.text.codePointCount(0, value.text.length) <= 4000) value else {
                val text = value.text.codePointTake(4000)
                value.copy(text = text, selection = TextRange(value.selection.start.coerceAtMost(text.length), value.selection.end.coerceAtMost(text.length)), composition = null)
            }
            accept(limited)
        },
    )
}

/** Recessed dark outer trough and subtle top specular shine around the composer field, matching web and Apple. */
@Composable internal fun ComposerShell(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val light = CaperThemeStore.active.isLight
    val outerBrush = if (light) {
        Brush.verticalGradient(listOf(Color(0xFF0F172A).copy(alpha = 0.055f), Color(0xFF0F172A).copy(alpha = 0.085f)))
    } else {
        Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.42f), Color.Black.copy(alpha = 0.52f)))
    }
    val outerBorder = if (light) Color(0xFF0F172A).copy(alpha = 0.10f) else Color.White.copy(alpha = 0.055f)
    Box(
        modifier
            .clip(RoundedCornerShape(RadiusComposer + 4.dp))
            .background(outerBrush)
            .border(1.dp, outerBorder, RoundedCornerShape(RadiusComposer + 4.dp))
            .padding(4.dp),
    ) {
        content()
    }
}

/**
 * A composer's field: the composer surface, botanical green while focused. [floating] (the channel and thread
 * composers over their conversation) keeps only the fill, without a border, focused or not.
 */
@Composable internal fun composerFieldColors(floating: Boolean = false): TextFieldColors {
    val light = CaperThemeStore.active.isLight
    val unfocused = if (light) Color(0xFF0F172A).copy(alpha = 0.09f) else Color.White.copy(alpha = 0.08f)
    val colors = OutlinedTextFieldDefaults.colors(
        focusedContainerColor = SurfaceComposer,
        unfocusedContainerColor = SurfaceComposer,
        focusedBorderColor = TerracottaBright.copy(alpha = 0.58f),
        unfocusedBorderColor = unfocused,
    )
    return if (!floating) colors else colors.copy(
        disabledContainerColor = SurfaceComposer,
        focusedIndicatorColor = Color.Transparent,
        unfocusedIndicatorColor = Color.Transparent,
        disabledIndicatorColor = Color.Transparent,
        errorIndicatorColor = Color.Transparent,
    )
}

/** Web's `.chat-counter`: shown from 3,000 characters, toned toward the 4,000 limit. */
@Composable private fun ColumnScope.DraftCounter(text: String) {
    val count = text.codePointCount(0, text.length)
    if (count >= 3000) Text("${"%,d".format(java.util.Locale.US, count)} / 4,000", Modifier.align(Alignment.End), color = counterTone(count), fontSize = 10.sp, style = TabularNumbers)
}

/** One flat row of the composer's `:` emoji / `@` mention popup. */
@Composable private fun SuggestionRow(selected: Boolean, description: String, choose: () -> Unit, content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 48.dp)
        .background(if (selected) Terracotta.copy(alpha = 0.18f) else Color.Transparent)
        .clickable(role = Role.Button, onClick = choose)
        .semantics { contentDescription = description; if (selected) this.selected = true }
        .padding(horizontal = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
    content = content,
)

/** A person (avatar, display name over a muted `@username`) or a special (`@everyone` over its muted description). */
@Composable private fun MentionSuggestionRow(candidate: MentionCandidate, selected: Boolean, action: String = "Mention", choose: () -> Unit) {
    val primary = if (candidate.special) "@${candidate.username}" else candidate.label
    val secondary = if (candidate.special) candidate.label else "@${candidate.username}" + if (candidate.invited) " · Already invited" else ""
    SuggestionRow(selected, "$action $primary, $secondary", choose) {
        if (candidate.special) Box(Modifier.size(28.dp), contentAlignment = Alignment.Center) {
            Icon(painterResource(R.drawable.lucide_users), null, Modifier.size(18.dp), tint = TextMuted)
        } else Avatar(candidate.label, 28.dp, avatarId = candidate.avatarId, avatarAsset = candidate.avatarAsset, avatarUrl = candidate.avatarUrl)
        Column(Modifier.weight(1f)) {
            Text(primary, color = Text, fontSize = 13.sp, lineHeight = 18.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(secondary, color = TextMuted, fontSize = 11.sp, lineHeight = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/**
 * An exact-username field ([content] applies `field` to it) with [people] suggested inline below it when its
 * text matches someone (`usernameSuggestions`). Focus changes must not collapse the list and move nearby controls.
 * While the list is open Up/Down move, Enter or the
 * IME action (`imeAction`, which runs `closed` otherwise) fills in the highlighted username, and Escape hides the
 * list without closing the dialog. Choosing never submits; the list stays hidden until the text changes.
 */
@Composable private fun UsernameSuggestions(
    username: String, onUsername: (String) -> Unit, people: List<MentionCandidate>,
    content: @Composable (field: Modifier, imeAction: (closed: () -> Unit) -> Unit) -> Unit,
) {
    var dismissedAt by remember { mutableStateOf<String?>(null) }
    // Hidden only until the text changes: coming back to the same text later lists again.
    LaunchedEffect(username) { if (username != dismissedAt) dismissedAt = null }
    var escaping by remember { mutableStateOf(false) }
    val rows = if (username != dismissedAt) usernameSuggestions(people, username) else emptyList()
    var selected by remember(rows) { mutableIntStateOf(0) }
    fun choose(index: Int) = rows.getOrNull(index)?.let { dismissedAt = it.username; onUsername(it.username) }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        content(
            Modifier.onPreviewKeyEvent { event ->
                when {
                    // Dialogs close on Escape's key-up: swallow the one whose key-down hid the list.
                    event.key == Key.Escape && event.type == KeyEventType.KeyUp -> escaping.also { escaping = false }
                    rows.isEmpty() || event.type != KeyEventType.KeyDown -> false
                    event.key == Key.DirectionDown -> { selected = (selected + 1) % rows.size; true }
                    event.key == Key.DirectionUp -> { selected = (selected - 1 + rows.size) % rows.size; true }
                    event.key == Key.Enter || event.key == Key.NumPadEnter -> { choose(selected); true }
                    event.key == Key.Escape -> { dismissedAt = username; escaping = true; true }
                    else -> false
                }
            },
            { closed -> if (rows.isEmpty()) closed() else choose(selected) },
        )
        if (rows.isNotEmpty()) Surface(Modifier.fillMaxWidth(), color = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
            Column(Modifier.padding(vertical = 4.dp)) {
                rows.forEachIndexed { index, person ->
                    key(person.username) { MentionSuggestionRow(person, index == selected, "Select") { selected = index; choose(index) } }
                }
            }
        }
    }
}

/** Web's empty-channel stage: channel managers can create the first channel; narrow screens keep Browse spaces. */
@Composable private fun EmptyChannel(state: AppUiState, narrow: Boolean, show: (Overlay) -> Unit, openNavigation: () -> Unit, browseChannels: () -> Unit, messageOwner: (Member) -> Unit, onReportSquishes: (Int, Int) -> Unit, modifier: Modifier) {
    val detail = state.selectedSpace
    // A space with channels is still opening one; do not flash the empty state.
    if (state.busy && detail?.channels?.isNotEmpty() == true) return Box(modifier.fillMaxSize().background(SurfaceConversation))
    val manageChannels = state.spaceBits.holds(Permission.MANAGE_CHANNELS)
    val noSpaces = state.spaces.none { !it.demo }
    // A space with nothing to browse points people at whoever can add channels (web).
    val noChannels = !noSpaces && detail != null && detail.channels.isEmpty() && detail.channelInvitations.isEmpty()
    // The API lists the owner first.
    val owner = detail?.members?.firstOrNull { it.owner && it.id != state.account?.id }
    Box(modifier.fillMaxSize().background(SurfaceConversation)) {
        if (narrow) BrowseButton("Browse spaces", R.drawable.lucide_hash, openNavigation, Modifier.align(Alignment.TopStart).padding(start = 11.dp, top = 8.dp))
        Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            key(detail?.space?.id ?: "no-space") {
                SquishyCaperMascot(size = 144.dp, onReportSquishes = onReportSquishes)
            }
            Text(if (noSpaces) "Start a conversation" else if (noChannels) "No channels yet" else "No joined channels", fontWeight = FontWeight.Bold)
            Text(when {
                noSpaces -> "Create a space for your people, or start a direct message."
                noChannels && manageChannels -> "Create a channel to start a conversation."
                noChannels -> "Ask ${owner?.displayName ?: "the space owner"} to create one."
                manageChannels -> "Browse channels or create one to start a conversation."
                else -> "Browse channels to find a conversation, or accept a private channel invitation."
            }, color = TextMuted, fontSize = 12.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            // One primary action (web); the rest are secondary.
            // Each action leads with its icon, as on web.
            @Composable fun Action(label: String, icon: Int, primary: Boolean, onClick: () -> Unit) {
                val content: @Composable RowScope.() -> Unit = {
                    Icon(painterResource(icon), null, Modifier.size(16.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(label)
                }
                if (primary) Button(onClick, shape = MaterialTheme.shapes.small, colors = primaryButtonColors(), content = content)
                else OutlinedButton(onClick, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors(), content = content)
            }
            // Lists every channel in the sidebar (with search), in the Browse drawer on phones.
            if (noChannels && !manageChannels && owner != null) Action("Message ${owner.displayName}", R.drawable.lucide_message_circle, primary = true) { messageOwner(owner) }
            if (!noSpaces && !noChannels) Action("Browse channels", R.drawable.lucide_search, primary = !manageChannels, onClick = browseChannels)
            if (manageChannels) Action("Create channel", R.drawable.lucide_plus, primary = true) { show(Overlay.CreateChannel()) }
            if (noSpaces) Action("Create your first space", R.drawable.lucide_plus, primary = true) { show(Overlay.CreateSpace) }
            Action("New direct message", R.drawable.lucide_plus, primary = false) { show(Overlay.StartDirect) }
        }
    }
}

/** Web's `.navigation-toggle`: a bordered icon-and-label button shown on narrow screens. */
@Composable private fun BrowseButton(label: String, icon: Int, open: () -> Unit, modifier: Modifier = Modifier) {
    Surface(open, modifier.heightIn(min = 34.dp), shape = MaterialTheme.shapes.small, color = Color.Transparent, contentColor = TextMuted, border = BorderStroke(1.dp, Border)) {
        Row(Modifier.padding(horizontal = 9.dp, vertical = 7.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(painterResource(icon), null, Modifier.size(15.dp))
            Text(label, fontSize = 11.sp, fontWeight = FontWeight.Bold)
        }
    }
}

@Composable private fun MessageTimeline(state: AppUiState, viewModel: CaperViewModel, modifier: Modifier, inThread: Boolean = false, listState: LazyListState = rememberLazyListState(), follow: TimelineFollow = remember { TimelineFollow() }, overlap: Dp = 0.dp, onInvitePeople: (() -> Unit)? = null, pendingStatus: @Composable () -> Unit = {}) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val view = LocalView.current
    val displacement = remember(listState, state.selectedChannel?.id, if (inThread) state.thread?.rootId else null) { TimelineDisplacement() }
    // The most fingers down in the current touch. A multi-finger swipe (some phones' screenshot
    // gesture) scrolls but isn't reading, so it keeps the keyboard, as on web.
    val fingers = remember { intArrayOf(0) }
    // Drag interactions exclude automatic following, paging and viewport changes.
    LaunchedEffect(listState, focus, keyboard, displacement) {
        listState.interactionSource.interactions.collect { interaction ->
            if (interaction is DragInteraction.Start) {
                displacement.clear()
                if (fingers[0] <= 1) {
                    focus.clearFocus()
                    keyboard?.hide()
                }
            }
        }
    }
    var actionTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var pickerTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var forwardTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var conversationTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var deleteTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var historyTarget by remember { mutableStateOf<ChatMessage?>(null) }
    // Message ID and the pressed chip's emoji.
    var reactorsTarget by remember { mutableStateOf<Pair<String, String>?>(null) }
    // Mentions, author avatars and author names share the same profile sheet.
    var mentionTarget by remember { mutableStateOf<MentionCard?>(null) }
    // A sheet or dialog over the history leaves focus nowhere when it closes; it returns to
    // this history's composer, as on web and Win32.
    val covered = actionTarget != null || pickerTarget != null || forwardTarget != null || conversationTarget != null ||
        deleteTarget != null || historyTarget != null || reactorsTarget != null || mentionTarget != null
    var wasCovered by remember { mutableStateOf(false) }
    LaunchedEffect(covered) {
        if (wasCovered && !covered) viewModel.returnFocusToComposer(if (inThread) state.thread?.rootId else null)
        wasCovered = covered
    }
    // Above the list, so new messages scrolling a row away don't close its viewer.
    val viewerHost = remember { MediaViewerHost() }
    // Remembered from the fields they derive from: typing, presence and the composer recompose this
    // timeline, and must not refilter, reproject and deep-compare the whole history each time.
    val messages = remember(inThread, state.messages, state.threadOnlyRows, state.contextStart, state.contextEnd, state.pinIntents, state.editIntents) {
        (if (inThread) state.displayedMessages else state.displayedChannelMessages).filter { it.deletedAt == null }
    }
    // Cut the loaded reactions' emoji artwork off the main thread, newest first and within half the crop
    // cache: a row scrolling into view would otherwise decode a whole 1024px sprite sheet there for its chips.
    val appContext = LocalContext.current.applicationContext
    LaunchedEffect(messages) {
        kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            messages.asReversed().asSequence().flatMap { it.reactions }.map { it.emoji }.distinct().take(96).forEach { EmojiArtwork.bitmap(appContext, it) }
        }
    }
    val rowState = rememberMessageRowState(state)
    // Profile and mention taps read the newest state, so the row callbacks stay the same instances.
    val latest by rememberUpdatedState(state)
    // Runs of blocked authors' messages collapse; Show reveals one run, in memory only.
    var revealedRuns by remember { mutableStateOf(emptySet<String>()) }
    var blockTarget by remember { mutableStateOf<BlockedAccount?>(null) }
    val selfId = state.chatAuthorId ?: state.account?.id
    val blocked = rowState.blockedIds
    val rows = remember(messages, blocked, selfId, revealedRuns) { timelineRows(groupBlocked(messages, blocked, selfId, revealedRuns)) }
    // Mark unread this visit puts the divider at that message, in the channel, DM or thread it was used in.
    val marked = state.markedUnread?.takeIf { it.channelId == state.selectedChannel?.id && it.rootId == (if (inThread) state.thread?.rootId else null) }
    val newMessagesId = marked?.messageId ?: if (!inThread && state.visit == null && !state.feedbackShown && state.selectedDirectId == null && state.selectedChannel?.direct == false)
        remember(state.messages, state.threadOnlyRows, state.contextStart, state.contextEnd, state.channelVisitUnread, state.hasMoreMessages, blocked, selfId) {
            chat.caper.android.data.channelNewMessagesId(state.channelMessages, state.channelVisitUnread, state.hasMoreMessages, blocked, selfId)
        } else null
    // Acknowledge visible unread thread replies on scroll/layout changes and foreground return,
    // without polling at 1 Hz when there are no unread replies in this thread.
    val threadLifecycle = LocalLifecycleOwner.current.lifecycle
    val threadUnreadSeq = if (inThread) state.thread?.rootId?.let { state.unreadThreads[it] } else null
    LaunchedEffect(inThread, state.selectedChannel?.id, state.thread?.rootId, threadUnreadSeq, rows, threadLifecycle) {
        if (!inThread || threadUnreadSeq == null) return@LaunchedEffect
        val channel = state.selectedChannel?.id ?: return@LaunchedEffect
        val root = state.thread?.rootId ?: return@LaunchedEffect
        val repliesById = rows.asSequence()
            .filterIsInstance<TimelineRow.Message>()
            .map { it.message }
            .filter { it.threadRootId == root }
            .associateBy { it.id }
        if (repliesById.isEmpty()) return@LaunchedEffect
        threadLifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            snapshotFlow {
                val layout = listState.layoutInfo
                val bottomLimit = layout.viewportEndOffset - layout.afterContentPadding
                var maxSeq: String? = null
                for (item in layout.visibleItemsInfo) {
                    val bottom = item.offset + item.size
                    if (bottom > layout.viewportStartOffset && bottom <= bottomLimit) {
                        val reply = repliesById[item.key] ?: continue
                        if (maxSeq == null || chat.caper.android.data.compareSeqStrings(reply.seq, maxSeq) > 0) {
                            maxSeq = reply.seq
                        }
                    }
                }
                maxSeq
            }.distinctUntilChanged().collect { seq ->
                if (seq != null) viewModel.threadReplyVisible(channel, root, seq)
            }
        }
    }
    val listedPending = state.pendingMessage?.takeIf { inThread || it.threadRootId == null }
    // Your in-flight message, then the ones queued behind it, in sending order.
    val outgoing = remember(listedPending, state.queuedMessages, inThread) { listOfNotNull(listedPending) + state.queuedMessages.filter { inThread || it.threadRootId == null } }
    val clientIds = remember(messages, outgoing) { messages.map { it.clientMessageId } + outgoing.map { it.clientMessageId } }
    // Rows sent or received while the reader is at the live end settle in; see Arrivals.
    val arrivals = remember { Arrivals() }
    arrivals.observe(
        if (inThread) "thread" else "channel",
        (if (inThread) state.thread?.rootId else state.selectedChannel?.id).orEmpty(),
        clientIds,
        !state.messagesLoading && state.messagesError == null &&
            if (inThread) state.thread?.let { !it.loading && !it.hasNewer } == true else !state.hasNewerMessages && !state.loadingNewer,
    )
    LaunchedEffect(state.focusRevision, state.selectedChannel?.id) {
        val target = state.focusedMessageId ?: return@LaunchedEffect
        val run = rows.filterIsInstance<TimelineRow.Blocked>().firstOrNull { it.run.messages.any { message -> message.id == target } }
        if (run != null && !run.run.revealed) {
            revealedRuns = revealedRuns + run.run.key
            withFrameNanos { }
        }
        val focusedRows = timelineRows(groupBlocked(messages, blocked, selfId, revealedRuns))
        val index = focusedRows.indexOfFirst { row -> row is TimelineRow.Message && row.message.id == target }
        if (index >= 0) listState.scrollToItem(index + if (inThread) 0 else 1, -listState.layoutInfo.viewportSize.height / 3)
    }
    LaunchedEffect(state.account?.id, state.selectedSpace?.space?.id, state.selectedChannel?.id, state.selectedDirectId) {
        actionTarget = null
        pickerTarget = null
        reactorsTarget = null
        mentionTarget = null
        forwardTarget = null
        conversationTarget = null
        deleteTarget = null
        historyTarget = null
        blockTarget = null
        revealedRuns = emptySet()
        viewerHost.open = null
    }
    HostedMediaViewer(viewerHost, state, viewModel::reportAttachmentFailure)
    // Web's chat phases: loading, failed first load, then the conversation.
    if (state.messagesLoading) {
        SideEffect { follow.settled = false; displacement.clear() }
        return MessageSkeleton(modifier.clipToBounds().padding(bottom = overlap))
    }
    state.messagesError?.let { error -> return Box(modifier.fillMaxWidth().padding(bottom = overlap), contentAlignment = Alignment.Center) {
        Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(error, color = TextMuted, fontSize = 13.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            OutlinedButton(viewModel::retryMessages, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
                colors = ButtonDefaults.outlinedButtonColors(containerColor = SurfaceRaised, contentColor = Text)) { Text("Try again", fontSize = 12.sp) }
        }
    } }
    val threadRoot = if (inThread) messages.firstOrNull { it.id == state.thread?.rootId } else null
    val expectedThreadReplies = threadRoot?.let { it.thread?.replyCount ?: 0 } ?: 2
    val skeletonPending = inThread && state.thread?.loading == true && expectedThreadReplies > 0 && messages.none { it.threadRootId == state.thread.rootId }
    var skeletonRoot by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(skeletonPending, state.thread?.rootId) {
        val rootId = state.thread?.rootId
        if (!skeletonPending || rootId == null) {
            skeletonRoot = null
            return@LaunchedEffect
        }
        skeletonRoot = null
        delay(150L)
        skeletonRoot = rootId
    }
    val skeleton = skeletonPending && skeletonRoot == state.thread?.rootId
    val empty = messages.isEmpty() && outgoing.isEmpty() && state.pendingMessage == null && !(inThread && state.thread?.loading == true)
    val firstRow = if (inThread) 0 else 1
    val newer = !inThread && state.hasNewerMessages
    val keys = remember(rows) { rows.map { it.key } }
    val followReactions = remember(messages) { messages.takeLast(FOLLOW_REACTION_ROWS).map { it.reactions } }
    val threadPaging = state.thread?.loading == true && !skeleton
    // The newest of your outgoing messages: each send, queued or not, reveals the latest row.
    FollowLatest(listState, follow, FollowFrame(keys, outgoing.lastOrNull()?.clientMessageId,
        clientIds = clientIds,
        loadingOlder = if (inThread) threadPaging else state.loadingOlder,
        historical = if (inThread) state.thread?.hasNewer == true else state.hasNewerMessages,
        loadingNewer = if (inThread) threadPaging && state.thread?.hasNewer == true else state.loadingNewer,
        reactions = followReactions,
        jump = state.focusRevision.takeIf { state.focusedMessageId?.let { id -> messages.any { it.id == id } } == true }),
        firstRow, firstRow + rows.size + outgoing.size + listOf(skeleton, empty, newer).count { it } - 1, ready = !skeleton, displacement = displacement)
    // Screen readers hear the newest message as it arrives (web's polite live region); a blocked
    // person's message stays collapsed for them too, and leaves the last announcement in place.
    var announcement by remember { mutableStateOf("") }
    val latestMessage = messages.lastOrNull()
    LaunchedEffect(latestMessage?.id, inThread) {
        if (!inThread && latestMessage != null && !collapsesFor(latestMessage, blocked, selfId)) announcement = messageAnnouncement(latestMessage)
    }
    if (announcement.isNotEmpty()) Box(Modifier.size(0.dp).semantics { liveRegion = LiveRegionMode.Polite; contentDescription = announcement })
    // The "You’re viewing older messages" toast: shown away from the newest row of a list that reaches the live end,
    // counting other people's arrivals meanwhile, and always over a channel's detached window (see the overlay).
    val jump = remember(listState, if (inThread) state.thread?.rootId else state.selectedChannel?.id) { JumpToLatest() }
    // The unread banner the reader dismissed in this channel: it stays away until another divider.
    val unreadDismissal = remember(state.selectedChannel?.id) { mutableStateOf<String?>(null) }
    val atLiveEnd by rememberUpdatedState(if (inThread) state.thread?.let { !it.loading && !it.hasNewer } == true else !state.hasNewerMessages && !state.loadingNewer)
    val jumpThreshold = with(LocalDensity.current) { 80.dp.roundToPx() }
    LaunchedEffect(jump, jumpThreshold) {
        snapshotFlow { listState.layoutInfo.let { jumpToLatestShown(jump.shown, atLiveEnd, it.rowsBelow(), it.distanceFromEnd(), jumpThreshold) } }
            .collect { away -> if (!away) jump.hide() else if (!jump.jumping) jump.shown = true }
    }
    LaunchedEffect(jump, messages) {
        val before = jump.known
        jump.known = messages.mapTo(HashSet()) { it.id }
        if (before == null) return@LaunchedEffect
        // Others' messages at the live end: a faint tick, and counted on the toast while the reader is up in the list.
        val arrived = liveArrivals(before, messages, selfId, blocked)
        if (arrived > 0 && atLiveEnd) Haptics.arrival(view)
        if (jump.shown) jump.unseen += arrived
    }
    val jumpScope = rememberCoroutineScope()
    val stillJump = reducedMotion()
    // Rows recede under the composer only with animations on (see [recede]).
    val recedes = !reducedMotion()
    val jumpToLatest = {
        jump.hide()
        jump.jumping = true
        jumpScope.launch {
            try {
                val info = listState.layoutInfo
                val last = info.totalItemsCount - 1
                // Animated within a few screens; farther (or with animations off) it goes at once.
                if (last >= 0) {
                    if (!stillJump && info.distanceFromEnd() <= info.viewportSize.height * 3) listState.animateScrollToItem(last)
                    listState.scrollToItem(last, PAST_END)
                }
            } finally { jump.jumping = false }
        }
        Unit
    }
        // The list's content reads these instead of [state]: a new state (typing, presence, the composer) would otherwise
    // rebuild the list's item content and recompose every visible row.
    val olderError = state.olderError
    val hasMoreMessages = state.hasMoreMessages
    val loadingOlder = state.loadingOlder
    val newerError = state.newerError
    val loadingNewer = state.loadingNewer
    val threadRootId = state.thread?.rootId
    val focusedId = state.focusedMessageId
    // Paint only: the highlight fades while [focusedId] keeps steering scrolling, paging and following.
    val jumpGlow = rememberJumpHighlight(focusedId, state.focusRevision)
    val ownId = state.account?.id ?: state.chatAuthorId
    val unreadThreads = state.unreadThreads
    val rowPendingStatus by rememberUpdatedState(pendingStatus)
    val emptyNotes = empty && state.selectedDirect?.isSelf(state.account?.id) == true
    val emptyConversationId = state.selectedChannel?.id ?: state.selectedDirectId ?: "empty"
    val emptyDetail = if (!empty || emptyNotes || state.visit != null) null else state.selectedChannel?.name.orEmpty().let { name ->
        when {
            state.selectedChannel?.direct != true -> "Start the conversation in #$name."
            // The Caper DM: each top-level message becomes a report the team answers in its thread.
            state.selectedDirect?.peer?.team == true -> CAPER_DM_EMPTY_NOTE
            state.selectedDirect?.group != null -> "Only the people in this group can read it."
            else -> "Only you and $name can read this conversation."
        }
    }
    CompositionLocalProvider(LocalMediaViewerHost provides viewerHost) { Box(modifier.fillMaxWidth()) { LazyColumn(Modifier.fillMaxSize().displacementViewport(displacement)
        .pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    val down = awaitPointerEvent(PointerEventPass.Initial).changes.count { it.pressed }
                    fingers[0] = if (down == 0) 0 else maxOf(fingers[0], down)
                }
            }
        }, state = listState, reverseLayout = false,
        // The composer (including its reserved typing row) floats over the list's end: keep 6dp clear of the typing fade.
        contentPadding = PaddingValues(top = 8.dp, bottom = if (overlap > 0.dp) overlap + 6.dp else 8.dp),
        // As web: a short conversation rests on the composer rather than the header.
        verticalArrangement = Arrangement.Bottom) {
        if (!inThread) item(contentType = "history") {
            HistoryRow {
                when {
                    olderError != null -> { Text("Couldn’t load older messages.", color = TextMuted, fontSize = 11.sp); HistoryButton("Retry", onClick = viewModel::loadOlder) }
                    hasMoreMessages -> HistoryButton(if (loadingOlder) "Loading…" else "Load older messages", !loadingOlder, viewModel::loadOlder)
                    else -> Text("Beginning of conversation", color = TextMuted, fontSize = 11.sp)
                }
            }
        }
        // Keep the message keys stable while inserting purely presentational day boundaries.
        items(rows, key = { it.key }, contentType = { if (it is TimelineRow.Blocked) "blocked" else "message" }) { row ->
            val message = row.first
            val divider = startsDay(row)
            val revealed = if (row is TimelineRow.Blocked) row.run.revealed else collapsesFor(message, blocked, selfId)
            // The initial date stays outside the group; later dates stay within it.
            if (divider && row is TimelineRow.Blocked) DateDivider(message.createdAt)
            Column(Modifier.fillMaxWidth().timelineRowMotion(displacement, listState, row.key, recedes).drawBehind {
                if (revealed) {
                    drawRect(chat.caper.android.ui.Surface)
                    drawRect(Border, size = Size(2.dp.toPx(), size.height))
                }
            }) {
                if (divider && row !is TimelineRow.Blocked) DateDivider(message.createdAt)
                if (row is TimelineRow.Message && message.id == newMessagesId) Row(
                    Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    HorizontalDivider(Modifier.weight(1f), color = Terracotta, thickness = 1.dp)
                    Text("New messages", color = Terracotta, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                    HorizontalDivider(Modifier.weight(1f), color = Terracotta, thickness = 1.dp)
                }
                if (row is TimelineRow.Blocked) {
                    BlockedRunRow(row.run.messages.size, row.run.revealed) {
                        revealedRuns = if (row.run.revealed) revealedRuns - row.run.key else revealedRuns + row.run.key
                    }
                } else Column(Modifier.arrival(arrivals, message.clientMessageId).then(run {
                    // Selections use accent; pinned messages get a warm golden wash and left bar.
                    val threadRoot = !inThread && threadRootId == message.id
                    val isPinned = message.pin != null
                    val base = if (threadRoot) Terracotta.copy(alpha = 0.12f) else if (isPinned) {
                        PinGoldWash
                    } else Terracotta.copy(alpha = 0f)
                    val glow = jumpGlow.takeIf { it.id == message.id }
                    // A jump's 12% tint and 3dp edge (web's .chat-message-jump-target) crossfade back to the row's own look.
                    Modifier.drawBehind {
                        val strength = glow?.strength ?: 0f
                        drawRect(lerp(base, Terracotta.copy(alpha = 0.12f), strength))
                        val edge = 3.dp.toPx()
                        val leftX = if (layoutDirection == LayoutDirection.Rtl) size.width - edge else 0f
                        if (threadRoot || strength > 0f) {
                            val bar = if (threadRoot) 1f else strength
                            drawRect(Terracotta.copy(alpha = bar), topLeft = Offset(leftX, 0f), size = Size(edge, size.height))
                        } else if (isPinned) {
                            drawRect(PinGold, topLeft = Offset(leftX, 0f), size = Size(edge, size.height))
                        }
                    }
                })) {
                    ReactionMessageRow(
                        message, rowState, viewModel::setReaction, viewModel::retryReaction, viewModel::dismissReactionError,
                        openReactors = { target, emoji -> reactorsTarget = target.id to emoji },
                        openPicker = { pickerTarget = it },
                        openMention = { mentionTarget = mentionCard(it.id, it.username, latest) },
                        openAuthor = { mentionTarget = authorCard(it, latest) },
                        openActions = { actionTarget = it },
                        // A reply to a deleted or unavailable message says so instead of doing nothing.
                        openReference = { reference -> viewModel.goToMessage(message.copy(id = reference.id, threadRootId = reference.threadRootId), notify = true) {} },
                        openConversation = { message -> viewModel.openForwardedConversation(message, { conversationTarget = message }) },
                        openHistory = { historyTarget = it },
                        retryPin = viewModel::retryPin,
                        dismissPinError = viewModel::dismissPinError,
                        onAttachmentFailed = viewModel::reportAttachmentFailure,
                        grouped = message.id != newMessagesId && row is TimelineRow.Message && groupsWithPrevious(row.above, message, inThread, focusedId),
                        highlighted = actionTarget?.id == message.id || pickerTarget?.id == message.id,
                        jumpGlow = jumpGlow.takeIf { it.id == message.id },
                    )
                    if (!inThread && (message.threadRootId != null || (message.thread?.replyCount ?: 0) > 0)) Row(Modifier.padding(start = 62.dp, end = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                        val summary = message.thread?.takeIf { message.threadRootId == null }
                        val threadUnread = unreadThreads.containsKey(message.id)
                        val threadRootId = message.threadRootId ?: message.id
                        val threadInteractions = remember { MutableInteractionSource() }
                        LaunchedEffect(threadInteractions, threadRootId) {
                            threadInteractions.interactions.collect { interaction ->
                                if (interaction is HoverInteraction.Enter || interaction is PressInteraction.Press || interaction is FocusInteraction.Focus) {
                                    viewModel.prefetchThread(threadRootId)
                                }
                            }
                        }
                        // Web's name for the summary; the faces, dot and styled count are not read one by one.
                        TextButton({ viewModel.openThread(threadRootId) }, modifier = Modifier.fillMaxWidth().semantics {
                            if (summary != null) contentDescription = "View thread with ${summary.replyCount} ${if (summary.replyCount == 1) "reply" else "replies"}${if (threadUnread) ", unread" else ""}"
                        }, interactionSource = threadInteractions, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 2.dp), shape = MaterialTheme.shapes.small) {
                            summary?.participants?.forEach {
                                Avatar(it.name, 24.dp, Modifier.clearAndSetSemantics {}, avatarId = it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl)
                                Spacer(Modifier.width(6.dp))
                            }
                            // As on web: the reply count in bold terracotta, then a quiet "View thread".
                            if (summary != null) Text(modifier = Modifier.clearAndSetSemantics {}, text = buildAnnotatedString {
                                withStyle(SpanStyle(color = TerracottaBright, fontWeight = FontWeight.Bold)) {
                                    append("${summary.replyCount} ${if (summary.replyCount == 1) "reply" else "replies"}")
                                }
                                if (threadUnread) {
                                    withStyle(SpanStyle(color = PinGold)) { append("  ● Unread") }
                                }
                                withStyle(SpanStyle(color = TextMuted)) { append("  View thread") }
                            }) else Text("Replied to a thread · View thread")
                            Spacer(Modifier.weight(1f))
                        }
                    }
                }
            }
        }
        if (skeleton) item("thread-loading", contentType = "skeleton") {
            MessageSkeleton(rows = 2, label = "Loading thread replies")
        }
        outgoing.forEachIndexed { index, pending -> item("pending:${pending.clientMessageId}", contentType = "pending") {
            val before = outgoing.getOrNull(index - 1)
            Column(Modifier.displacement(displacement, listState, "pending:${pending.clientMessageId}").recede(listState, "pending:${pending.clientMessageId}", recedes)) {
                if ((before?.createdAt ?: messages.lastOrNull()?.createdAt)?.let { sameLocalDay(it, pending.createdAt) } != true) {
                    DateDivider(pending.createdAt)
                }
                // Your unsent message joins your run like a sent one; queued ones join the one before them.
                val grouped = if (before != null) pending.replyTo == null && sameLocalDay(before.createdAt, pending.createdAt)
                    else groupsWithPrevious((rows.lastOrNull() as? TimelineRow.Message)?.message, pending.author?.id ?: selfId, pending.createdAt,
                        pending.threadRootId, threadContext = pending.replyTo != null, jumpTarget = focusedId)
                Column(Modifier.arrival(arrivals, pending.clientMessageId)) {
                    pending.replyTo?.let { reference ->
                        // Like a sent reply's quote, it opens the original (or says it's unavailable).
                        ReplyContext(reference, rowState, pending.clientMessageId, if (reference.deleted) null else ({
                            viewModel.openReply(reference)
                        }))
                    }
                    MessageRow(pending.author?.name ?: "You", pending.author?.isGuest == true, pending.createdAt, pending.text, true, pending.author?.avatarId, pending.attachments, grouped = grouped,
                        admin = pending.author?.admin == true, avatarAsset = pending.author?.avatarAsset, avatarUrl = pending.author?.avatarUrl, gif = pending.gif, embeds = pending.embeds)
                    if (pending === listedPending) Box(Modifier.padding(start = 62.dp, end = 18.dp)) { Column { rowPendingStatus() } }
                }
            }
        } }
        if (empty) item(contentType = "empty") { Box(Modifier.fillParentMaxSize(), contentAlignment = Alignment.Center) {
            // Inset like messages, so longer notes wrap clear of the edges on phones.
            Column(Modifier.padding(horizontal = 18.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(7.dp)) {
                key(emptyConversationId, inThread) {
                    SquishyCaperMascot(
                        size = if (inThread) 116.dp else 144.dp,
                        onReportSquishes = viewModel::reportSquishes,
                    )
                }
                if (emptyNotes) {
                    Text("You can message yourself here to keep notes, reminders, and ideas.", color = TextMuted, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                } else {
                    Text("No messages yet.", color = TextMuted)
                    if (emptyDetail != null) Text(emptyDetail, color = TextMuted, fontSize = 12.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    if (!inThread && onInvitePeople != null) {
                        Spacer(Modifier.height(6.dp))
                        Button(onInvitePeople, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                            Icon(painterResource(R.drawable.lucide_user_plus), null, Modifier.size(16.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Invite people")
                        }
                    }
                }
            }
        } }
        // At the end of a jump's window, padded clear of the Jump to latest toast floating over it.
        if (newer) item(contentType = "history") {
            HistoryRow(Modifier.padding(top = 8.dp, bottom = 68.dp).heightIn(min = 44.dp)) {
                newerError?.let { Text(it, color = TextMuted, fontSize = 11.sp) }
                HistoryButton(if (loadingNewer) "Loading…" else if (newerError != null) "Retry newer messages" else "Load newer messages", !loadingNewer, viewModel::loadNewer)
            }
        }
    }
        // Over the list just above the composer, taking no space: centred, or an arrow at the right on a phone. A
        // detached window's button reloads the latest page and lands at its end.
        val detached = if (inThread) state.thread?.hasNewer == true else newer
        Box(Modifier.matchParentSize().padding(bottom = overlap)) {
            JumpToLatestOverlay(jump, detached, jumpToLatest, if (inThread) { { viewModel.loadThread() } } else viewModel::retryMessages)
        }
        // Web's unread banner over the list's top, while the visit's first unread message is above the viewport or
        // still in older history. Its own scope reads the scroll position, so scrolling recomposes only the banner.
        if (!inThread && !newer && !state.messagesLoading) {
            val dividerMessage = remember(messages, newMessagesId) {
                newMessagesId?.let { id -> messages.indexOfFirst { it.id == id } } ?: -1
            }
            val dividerItem = remember(rows, newMessagesId, firstRow) {
                newMessagesId?.let { id -> rows.indexOfFirst { it is TimelineRow.Message && it.first.id == id }.takeIf { it >= 0 }?.plus(firstRow) }
            }
            val oldestLoadedSeq = remember(messages) { messages.firstOrNull()?.seq?.toLongOrNull() }
            val visitSnapshot = state.channelVisitUnread?.takeIf { visit ->
                val readSeq = visit.readSeq?.toLongOrNull()
                state.selectedChannel?.direct == false && state.visit == null &&
                    visit.unreadCount != 0 &&
                    (oldestLoadedSeq == null || readSeq == null || oldestLoadedSeq > readSeq + 1L)
            }
            UnreadBannerOverlay(
                listState, unreadDismissal, newMessagesId, dividerMessage, dividerItem, messages.size,
                visitSnapshot, hasMoreMessages, loadingOlder,
                onLoad = viewModel::loadOlder,
                onJump = { item ->
                    jumpScope.launch {
                        val info = listState.layoutInfo
                        val rowsAway = (listState.firstVisibleItemIndex - item).coerceAtLeast(0)
                        val page = info.visibleItemsInfo.size.coerceAtLeast(1)
                        // Animated within a few screens; farther (or with animations off) it goes at once.
                        if (!stillJump && rowsAway <= page * 3) listState.animateScrollToItem(item) else listState.scrollToItem(item)
                    }
                },
                onRead = { viewModel.markOpenConversationRead(fromBanner = true) },
            )
        }
    } }
    actionTarget?.let { target ->
        val presented = state.displayedMessages.firstOrNull { it.id == target.id } ?: target
        MessageActionsSheet(
            presented, state,
            onDismiss = { actionTarget = null },
            setReaction = viewModel::setReaction,
            openPicker = { actionTarget = null; pickerTarget = presented },
            setPin = { id, active -> viewModel.setPin(id, active); actionTarget = null },
            onReply = if (inThread) null else ({ actionTarget = null; viewModel.replyInThread(presented) }),
            onPrefetchThread = if (inThread) null else ({ viewModel.prefetchThread(presented.threadRootId ?: presented.id) }),
            onReplyMessage = if (state.canParticipate && state.channelAllows(Permission.SEND_MESSAGES) && state.pendingMessage == null) ({ actionTarget = null; viewModel.replyTo(presented, inThread) }) else null,
            forward = { actionTarget = null; forwardTarget = presented },
            onEdit = if (viewModel.canEdit(presented)) ({ actionTarget = null; viewModel.startEditing(presented, inThread) }) else null,
            onDelete = if (viewModel.canDelete(presented)) ({ actionTarget = null; deleteTarget = presented }) else null,
            onHistory = { actionTarget = null; historyTarget = presented },
            onViewReactions = { presented.reactions.firstOrNull()?.let { reactorsTarget = presented.id to it.emoji }; actionTarget = null },
            onMarkUnread = viewModel.markUnreadAction(presented, inThread),
            blockLabel = presented.author.takeIf { state.account != null && !it.isGuest && it.id != selfId && (it.id in blocked || viewModel.blockTarget(it).canBlock) }?.let { author ->
                val target = viewModel.blockTarget(author)
                val name = if (target.username.isNotBlank()) "@${target.username}" else target.displayName
                if (author.id in blocked) "Unblock $name" else "Block $name"
            },
            onBlock = {
                actionTarget = null
                if (presented.author.id in blocked) viewModel.unblock(presented.author.id) else blockTarget = viewModel.blockTarget(presented.author)
            },
        )
    }
    blockTarget?.let { target -> BlockConfirmDialog(target, viewModel, { blockTarget = null }) }
    deleteTarget?.let { target -> key(target.id) { DeleteMessageDialog(target, viewModel) { deleteTarget = null } } }
    forwardTarget?.let { target -> key(target.id) { ForwardPickerSheet(target, viewModel) { forwardTarget = null } } }
    conversationTarget?.let { target ->
        val current = state.messages.firstOrNull { it.id == target.id }
        if (current != null && current.deletedAt == null && current.forward?.message != null) key(target.id) { ForwardConversationSheet(current, viewModel) { conversationTarget = null } }
        else LaunchedEffect(target.id) { conversationTarget = null }
    }
    historyTarget?.let { target ->
        val current = state.messages.find { it.id == target.id } ?: target
        if (current.deletedAt == null) MessageHistoryDialog(current, viewModel) { historyTarget = null }
        else LaunchedEffect(target.id) { historyTarget = null }
    }
    reactorsTarget?.let { (messageId, emoji) ->
        val presented = state.messages.firstOrNull { it.id == messageId }
        if (presented == null) LaunchedEffect(messageId) { reactorsTarget = null }
        else key(messageId) {
            ReactorsSheet(presented, emoji, state.chatAuthorId ?: state.account?.id, state.account, viewModel::reactors, state.profileRevision) { reactorsTarget = null }
        }
    }
    mentionTarget?.let { card ->
        key(card.id) {
            MentionCardSheet(card, { done, failed -> card.username?.let { viewModel.messageMentioned(card.id, it, done, failed) } }, state = state, viewModel = viewModel) { mentionTarget = null }
        }
    }
    pickerTarget?.let { target ->
        val canReact = state.canParticipate && (state.chatAuthorId ?: state.account?.id) != null && state.channelAllows(Permission.ADD_REACTIONS)
        if (canReact) EmojiPicker(onDismiss = { pickerTarget = null }, reactions = viewModel, spaceId = state.conversationSpaceId) { emoji ->
            pickerTarget = null
            Haptics.tap(view)
            viewModel.setReaction(target.id, emoji, true)
        } else LaunchedEffect(Unit) { pickerTarget = null }
    }
}

/** A flattened timeline row; [previous] decides the day divider. */
internal sealed interface TimelineRow {
    val key: String
    val first: ChatMessage
    val previous: ChatMessage?
    /** [above] is the message row directly above, for grouping: null under a blocked-messages row. */
    data class Message(val message: ChatMessage, override val previous: ChatMessage?, val above: ChatMessage?) : TimelineRow {
        override val key get() = message.id
        override val first get() = message
    }
    data class Blocked(val run: TimelineEntry.BlockedRun, override val previous: ChatMessage?) : TimelineRow {
        override val key get() = "blocked:${run.key}"
        override val first get() = run.first
    }
}

/**
 * Whether a date divider goes above [row], in a channel and in a thread alike: the first row shown
 * (a thread's root or, without it, its first reply) and each row on another local day than the one above.
 */
internal fun startsDay(row: TimelineRow, zoneId: ZoneId = ZoneId.systemDefault()): Boolean =
    row.previous.let { it == null || !sameLocalDay(it.createdAt, row.first.createdAt, zoneId) }

/** A revealed run lists its messages under its Hide row, without repeating the day divider. */
internal fun timelineRows(entries: List<TimelineEntry>): List<TimelineRow> = buildList {
    var previous: ChatMessage? = null
    entries.forEach { entry ->
        when (entry) {
            is TimelineEntry.Shown -> add(TimelineRow.Message(entry.message, previous, (lastOrNull() as? TimelineRow.Message)?.message))
            is TimelineEntry.BlockedRun -> {
                add(TimelineRow.Blocked(entry, previous))
                if (entry.revealed) entry.messages.forEachIndexed { index, message ->
                    add(TimelineRow.Message(message, if (index == 0) message else entry.messages[index - 1], entry.messages.getOrNull(index - 1)))
                }
            }
        }
        previous = entry.last
    }
}

/** What a message list last showed. Only [settled] (it was positioned since opening) survives recreation. */
internal class TimelineFollow(var settled: Boolean = false) {
    var last: FollowFrame? = null
    /** You sent from a historical context; the return to the newest page reveals it. */
    var sent = false
    var jump: Long? = null
    companion object { val Saver = Saver<TimelineFollow, Boolean>({ it.settled }, ::TimelineFollow) }
}

/**
 * One composition of a message list: its row keys, your pending send, paging state, whether it shows a historical
 * context window rather than the newest messages, the Go to message revision whose target it contains, and the
 * reactions on the last [FOLLOW_REACTION_ROWS] messages.
 */
internal data class FollowFrame(
    val keys: List<String>, val pendingId: String? = null, val loadingOlder: Boolean = false,
    val historical: Boolean = false, val loadingNewer: Boolean = false, val jump: Long? = null,
    val reactions: List<List<MessageReaction>> = emptyList(),
    val clientIds: List<String> = emptyList(),
)

/** Only a genuine live append, never a pending confirmation, page or focus jump. */
internal fun liveAppend(before: FollowFrame?, now: FollowFrame): Boolean {
    if (before == null || before.historical || now.historical || before.loadingOlder || now.loadingOlder ||
        before.loadingNewer || now.loadingNewer || before.jump != now.jump || before.clientIds.isEmpty()) return false
    // The same remembered list (a recomposition that changed no rows) never holds a new ID.
    if (before.clientIds === now.clientIds) return false
    // A remote row may arrive just before the pending row; confirmation retains its client ID.
    val prevIds = before.clientIds
    val currIds = now.clientIds
    val prevPending = before.pendingId
    val currPending = now.pendingId
    var i = 0
    var j = 0
    while (i < prevIds.size) {
        if (prevIds[i] == prevPending) { i++; continue }
        while (j < currIds.size && currIds[j] == currPending) j++
        if (j >= currIds.size || currIds[j] != prevIds[i]) return false
        i++
        j++
    }
    val beforeSet = HashSet<String>(prevIds.size * 2).apply { addAll(prevIds) }
    for (id in currIds) {
        if (id !in beforeSet) return true
    }
    return false
}

/** Recent rows whose reaction chips can grow the bottom of the list: more than a screen of short messages. */
internal const val FOLLOW_REACTION_ROWS = 20

/**
 * Web's timeline following, as the `(index, offset)` to request (or null to stay), updating [follow]. A Go to
 * message jump owns the viewport. Otherwise the list opens at the latest row once, always reveals your own send,
 * returns to the bottom when it goes back to the newest page (but not when you paged forward into it), keeps the
 * rows you were reading when an older page lands ([anchor]), and follows new rows only near the bottom ([near]) of
 * the live conversation.
 */
internal fun followScroll(follow: TimelineFollow, ready: Boolean, now: FollowFrame, lastIndex: Int, near: () -> Boolean, anchor: () -> Pair<Int, Int>?): Pair<Int, Int>? {
    val last = follow.last
    val jumped = now.jump != null && now.jump != follow.jump
    follow.last = now
    if (now.jump != null) follow.jump = now.jump
    val latest = lastIndex to PAST_END
    return when {
        !ready -> null
        jumped -> { follow.settled = true; null }
        !follow.settled -> if (now.keys.isEmpty()) null else latest.also { follow.settled = true; follow.sent = false }
        // Recreated: the restored position stands.
        last == null -> null
        now.pendingId != null && now.pendingId != last.pendingId -> latest.also { follow.sent = now.historical }
        last.historical && !now.historical -> if (last.loadingNewer && !follow.sent) null else latest.also { follow.sent = false }
        else -> (if (last.loadingOlder && !now.loadingOlder) anchor() else null)
            // Reaction chips can add/wrap a row without changing its key.
            ?: latest.takeIf { !now.historical && !last.historical &&
                (now.keys.lastOrNull() != last.keys.lastOrNull() || now.reactions != last.reactions) && near() }
    }
}

/** Applies [followScroll] before the next measure, so nothing flashes at the old position, and keeps a reader at the bottom when the visible part shrinks (the keyboard opening, the composer growing over the list's end) or a shown row grows. */
@Composable private fun FollowLatest(list: LazyListState, follow: TimelineFollow, now: FollowFrame, firstRow: Int, lastIndex: Int, ready: Boolean, displacement: TimelineDisplacement) {
    val threshold = with(LocalDensity.current) { 80.dp.roundToPx() }
    val still = reducedMotion()
    LaunchedEffect(list, displacement) {
        snapshotFlow { list.isScrollInProgress }.collect { scrolling ->
            if (scrolling) displacement.clear()
        }
    }
    LaunchedEffect(displacement, displacement.revision, still) {
        if (still) displacement.clear()
        else if (displacement.remaining > 0f) {
            val start = withFrameNanos { it }
            do {
                val elapsed = withFrameNanos { it } - start
                if (displacement.remaining == 0f) break
                displacement.remaining = 1f - EaseOut.transform((elapsed / (MOTION_BASE * 1_000_000f)).coerceIn(0f, 1f))
            } while (displacement.remaining > 0f)
        }
    }
    SideEffect {
        // The layout still shows the previous rows here.
        val animate = !still && ready && follow.settled && !list.isScrollInProgress &&
            list.layoutInfo.nearBottom(threshold) && liveAppend(follow.last, now)
        val jumped = now.jump != follow.last?.jump
        val confirmation = follow.last?.clientIds == now.clientIds
        val before = follow.last?.keys
        followScroll(follow, ready, now, lastIndex, { list.layoutInfo.nearBottom(threshold) }) {
            olderPageAnchor(list.layoutInfo.visibleItemsInfo.map { Triple(it.key, it.index, it.offset) }, before?.let { pageBoundary(it, now.keys) }) { key ->
                (key as? String)?.let(now.keys::indexOf)?.takeIf { it >= 0 }?.plus(firstRow)
            }
        }?.let { (index, offset) ->
            if (animate) displacement.capture(list) else if (!confirmation) displacement.clear()
            list.requestScrollToItem(index, offset)
        }
        if (still || jumped || !ready || now.historical || now.loadingOlder || now.loadingNewer) displacement.clear()
    }
    LaunchedEffect(list, follow, displacement) {
        var width = 0
        var height = 0
        var near = true
        var sizes = emptyMap<Any, Int>()
        snapshotFlow { list.layoutInfo }.collect { info ->
            // What the composer floating over the list's end (its reserved after-padding) leaves visible.
            val visible = info.viewportSize.height - info.afterContentPadding
            val currentWidth = info.viewportSize.width
            val delta = viewportHeightDelta(width, height, currentWidth, visible)
            val shrank = delta > 0
            width = currentWidth
            height = visible
            // A shown row measured taller (embeds arriving, a card loading after opening) pushes the end down.
            val scrolling = list.isScrollInProgress
            val grew = if (scrolling) {
                if (sizes.isNotEmpty()) sizes = emptyMap()
                false
            } else {
                val g = info.visibleItemsInfo.any { item -> sizes[item.key]?.let { item.size > it } == true }
                sizes = info.visibleItemsInfo.associate { it.key to it.size }
                g
            }
            val live = follow.settled && follow.last?.historical == false && info.totalItemsCount > 0
            if (live && near && (shrank || grew && !scrolling && !info.nearBottom(0))) {
                displacement.clear()
                list.requestScrollToItem(info.totalItemsCount - 1, PAST_END)
            } else if (delta != 0 && !(live && near) && follow.settled && info.totalItemsCount > 0 && !scrolling) {
                displacement.clear()
                list.dispatchRawDelta(delta.toFloat())
            } else {
                near = info.nearBottom(threshold)
            }
        }
    }
}

/** Vertical viewport height change at a steady width (>0 when shrinking for keyboard/composer, <0 when growing). */
internal fun viewportHeightDelta(previousWidth: Int, previousVisible: Int, width: Int, visible: Int): Int =
    if (previousWidth > 0 && previousVisible > 0 && width == previousWidth && visible > 0) previousVisible - visible else 0

/** A past-the-end offset bottom-aligns the last row, even one taller than the viewport. */
internal const val PAST_END = Int.MAX_VALUE / 2

private fun LazyListLayoutInfo.nearBottom(threshold: Int): Boolean = visibleItemsInfo.lastOrNull().let { last ->
    nearBottom(totalItemsCount, last?.index ?: -1, last?.let { it.offset + it.size } ?: 0, viewportEndOffset - afterContentPadding, threshold)
}

/** Web's at-bottom test: the last item ends within [threshold] of the content's end. An empty list is at the bottom. */
internal fun nearBottom(totalItems: Int, lastVisibleIndex: Int, lastVisibleEnd: Int, contentEnd: Int, threshold: Int): Boolean =
    totalItems == 0 || lastVisibleIndex == totalItems - 1 && lastVisibleEnd - contentEnd <= threshold

/**
 * After an older page lands: the first visible `(key, index, offset)` item whose index moved, as the new index and
 * the scroll offset that keeps it where it was. A header or thread root above the page keeps its index. The row the
 * page landed against ([boundary]) is passed over while another moved row is visible: it gains a previous message,
 * so its day divider or full header can drop, and holding its top would pull everything below it up (web's jump).
 */
internal fun olderPageAnchor(visible: List<Triple<Any, Int, Int>>, boundary: Any? = null, newIndex: (Any) -> Int?): Pair<Int, Int>? {
    fun anchor(skip: Any?) = visible.firstNotNullOfOrNull { (key, index, offset) ->
        if (skip != null && key == skip) null else newIndex(key)?.takeIf { it != index }?.let { it to -offset }
    }
    return anchor(boundary) ?: anchor(null)
}

/** The earlier rows' first key whose index moved: the row an older page landed against (after any thread root). */
internal fun pageBoundary(before: List<String>, now: List<String>): String? =
    before.withIndex().firstOrNull { (index, key) -> now.indexOf(key).let { it >= 0 && it != index } }?.value

/** Web's `.chat-history` buttons: older and newer messages or replies, all alike. */
@Composable private fun HistoryButton(label: String, enabled: Boolean = true, onClick: () -> Unit) = OutlinedButton(
    onClick, enabled = enabled, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp), colors = ButtonDefaults.outlinedButtonColors(contentColor = TextMuted),
) { Text(label, fontSize = 11.sp, fontWeight = FontWeight.Bold) }

/** A centred row of [HistoryButton]s (and their status text), as tall as the timeline's first row unless [modifier] says otherwise. */
@Composable private fun HistoryRow(modifier: Modifier = Modifier.height(44.dp), content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().then(modifier).padding(horizontal = 14.dp),
    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically, content = content,
)

/**
 * Web's `.chat-message-join`: one quiet line beside the newcomer's 34dp picture (which opens their
 * profile, as an author's does), then a user-plus icon, their clickable name, "joined the space." and
 * the time — inside [ReactionMessageRow] so actions, reactions, replies, pins and threads work like
 * normal messages.
 */
@Composable private fun JoinMessageRow(message: ChatMessage, openAuthor: ((ChatAuthor) -> Unit)?) {
    val hour24 = rememberHour24()
    val name = SpanStyle(color = Text, fontWeight = FontWeight.SemiBold)
    val styles = TextLinkStyles(name, hoveredStyle = name.copy(textDecoration = TextDecoration.Underline),
        focusedStyle = name.copy(textDecoration = TextDecoration.Underline))
    // A guest has no profile card: their name and picture stay plain.
    val open = openAuthor?.takeIf { !message.author.isGuest }
    val line = buildAnnotatedString {
        if (open == null) withStyle(name) { append(message.author.name) }
        else withLink(LinkAnnotation.Clickable("join:${message.id}", styles) { open(message.author) }) { append(message.author.name) }
        append(" joined the space.")
    }
    // As an author's avatar: a round ripple and a 48dp touch target that spills into the row's
    // padding. TalkBack uses the name link instead.
    val avatarProfile = if (open == null) Modifier.clearAndSetSemantics {} else Modifier
        .size(34.dp).wrapContentSize(unbounded = true).minimumInteractiveComponentSize()
        .clearAndSetSemantics {}.clip(CircleShape)
        .clickable(role = Role.Button, onClickLabel = "Open profile for ${message.author.name}") { open(message.author) }
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Avatar(message.author.name, 34.dp, modifier = avatarProfile, avatarId = message.author.avatarId,
            avatarAsset = message.author.avatarAsset, avatarUrl = message.author.avatarUrl)
        Spacer(Modifier.width(10.dp))
        Icon(painterResource(R.drawable.lucide_user_plus), null, Modifier.size(16.dp), tint = TerracottaBright)
        Spacer(Modifier.width(8.dp))
        Text(line, Modifier.weight(1f, fill = false), color = TextMuted, fontSize = 13.sp, lineHeight = 18.sp)
        Spacer(Modifier.width(8.dp))
        Text(timeLabel(message.createdAt, hour24), color = TextMuted, fontSize = 10.sp, maxLines = 1, softWrap = false)
    }
}

@Composable private fun DateDivider(createdAt: String) {
    val label = fullDateLabel(createdAt)
    if (label.isEmpty()) return
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        HorizontalDivider(Modifier.weight(1f), color = Border)
        Text(label, color = TextMuted, fontSize = 10.sp, fontWeight = FontWeight.Bold)
        HorizontalDivider(Modifier.weight(1f), color = Border)
    }
}

/**
 * The part of [AppUiState] that message rows read ([rememberMessageRowState]). Rows take this instead
 * of the whole state, so presence, typing, voice and other conversation-wide updates skip them.
 */
@androidx.compose.runtime.Immutable internal class MessageRowState(
    /** For mention and profile lookups ([mentionCard]): only the account, people, space members and DM peers are set. */
    val directory: AppUiState,
    val canParticipate: Boolean,
    /** Add reactions in the open channel (removing your own is always allowed). */
    val canAddReactions: Boolean,
    val focusedMessageId: String?,
    val threadRootId: String?,
    val blockedIds: Set<String>,
    /** Failed reaction saves by message ID, in save order. */
    val reactionErrors: Map<String, List<ReactionSaveUi>>,
    val pinSaves: Map<String, PinSaveUi>,
    val freshAttachmentUrls: Map<String, AttachmentUrls>,
    val attachmentProgress: Map<String, Int>,
    val localAttachmentPreviews: Map<String, String>,
    /** The message being edited in the composer, which its row highlights. */
    val editingMessageId: String?,
) {
    val account get() = directory.account
    val chatAuthorId get() = directory.chatAuthorId
}

/** Keeps the same [MessageRowState] while the fields rows read are unchanged. */
@Composable internal fun rememberMessageRowState(state: AppUiState): MessageRowState {
    val directory = remember(state.account, state.chatAuthorId, state.people, state.selectedSpace, state.directConversations) {
        AppUiState(account = state.account, chatAuthorId = state.chatAuthorId, people = state.people, selectedSpace = state.selectedSpace, directConversations = state.directConversations)
    }
    val blockedIds = remember(state.blocks) { state.blockedIds }
    // Reaction keys are "<message ID>:<emoji>"; message IDs never contain a colon.
    val reactionErrors = remember(state.reactionSaves) {
        state.reactionSaves.entries.filter { it.value.error != null }.groupBy({ it.key.substringBefore(':') }, { it.value })
    }
    val canParticipate = state.canParticipate
    val canAddReactions = state.channelAllows(Permission.ADD_REACTIONS)
    return remember(directory, canParticipate, canAddReactions, state.focusedMessageId, state.thread?.rootId, blockedIds, reactionErrors,
        state.pinSaves, state.freshAttachmentUrls, state.attachmentProgress, state.localAttachmentPreviews, state.composerEdit?.message?.id) {
        MessageRowState(directory, canParticipate, canAddReactions, state.focusedMessageId, state.thread?.rootId, blockedIds, reactionErrors,
            state.pinSaves, state.freshAttachmentUrls, state.attachmentProgress, state.localAttachmentPreviews, state.composerEdit?.message?.id)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun ReactionMessageRow(
    message: ChatMessage, state: MessageRowState,
    setReaction: (String, String, Boolean) -> Unit,
    retryReaction: (String, String) -> Unit,
    dismissReactionError: (String, String) -> Unit,
    openReactors: (ChatMessage, String) -> Unit,
    openPicker: (ChatMessage) -> Unit = {},
    retryPin: (String) -> Unit = {},
    dismissPinError: (String) -> Unit = {},
    openConversation: (ChatMessage) -> Unit = {},
    openHistory: (ChatMessage) -> Unit = {},
    onAttachmentFailed: (ChatAttachment, Int?) -> Unit = { _, _ -> },
    openMention: (MessageMention) -> Unit = {},
    openAuthor: ((ChatAuthor) -> Unit)? = null,
    openReference: ((MessageReply) -> Unit)? = null,
    /** Compact under the same person's previous message (`data/Grouping.kt`). */
    grouped: Boolean = false,
    inPins: Boolean = false,
    /** Kept highlighted while the message's action sheet or reaction picker is open. */
    highlighted: Boolean = false,
    /** This row's jump highlight, while it shows: its reply tint steps back under it, returning as it fades. */
    jumpGlow: JumpHighlight? = null,
    /** Only pinned cards opt in; nested links and controls consume their own taps. */
    openMessage: (() -> Unit)? = null,
    openActions: (ChatMessage) -> Unit,
) {
    val call = message.call
    if (call != null) { CallRecordRow(message, call, state, inPins); return }
    val own = state.chatAuthorId ?: state.account?.id
    val canReact = state.canParticipate && own != null
    val view = LocalView.current
    val interaction = remember(message.id) { MutableInteractionSource() }
    val pressing by interaction.collectIsPressedAsState()
    val hovered by interaction.collectIsHoveredAsState()
    val hoverWash = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.06f)
    // A deleted message keeps its header and place, without its content, quote, forward, pin or reactions.
    val deleted = message.deletedAt != null
    val join = !deleted && isJoin(message)
    val editingRow = !deleted && !inPins && state.editingMessageId == message.id
    // Pin ownership takes precedence over the mention wash; inline mention pills remain visible.
    val mentioned = message.pin == null && mentionsMe(message.content.mentions, message.author.id, state.account?.id ?: state.chatAuthorId)
    val replyWash = !deleted && message.replyTo != null && message.pin == null && state.threadRootId != message.id
    val replyToMe = replyWash && own != null && message.author.id != own && message.replyTo?.author?.id == own
    val replyWashColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.03f)
    val groupGap = if (grouped || inPins || join) 0.dp else 12.dp
    Column(Modifier.padding(top = groupGap).drawBehind {
        if (editingRow) {
            drawRect(TerracottaBright.copy(alpha = 0.13f))
            val edge = 3.dp.toPx()
            drawRect(TerracottaBright, topLeft = Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - edge else 0f, 0f), size = Size(edge, size.height))
            val rail = 1.dp.toPx()
            drawRect(TerracottaBright.copy(alpha = 0.35f), topLeft = Offset.Zero, size = Size(size.width, rail))
            drawRect(TerracottaBright.copy(alpha = 0.35f), topLeft = Offset(0f, size.height - rail), size = Size(size.width, rail))
            return@drawBehind
        }
        // The reply tint gives way to a jump's highlight (web's jump target wins); a mention's stays.
        val reply = 1f - (jumpGlow?.strength ?: 0f)
        val tint = if (replyToMe) (if (mentioned) 0.08f + 0.04f * reply else 0.12f * reply) else if (mentioned) 0.08f else 0f
        if (tint > 0f) {
            drawRect(Terracotta.copy(alpha = tint))
            val edge = 2.dp.toPx()
            drawRect(Terracotta.copy(alpha = if (mentioned) 1f else reply), topLeft = Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - edge else 0f, 0f), size = Size(edge, size.height))
        } else if (replyWash && reply > 0f) drawRect(replyWashColor.copy(alpha = replyWashColor.alpha * reply))
    }.hoverable(interaction).drawBehind {
        if (pressing) drawRect(Text.copy(alpha = 0.08f))
        else if (hovered || highlighted) drawRect(hoverWash)
    }) {
        message.pin?.takeIf { !deleted }?.let { pin ->
            val pinInteraction = remember(message.id) { MutableInteractionSource() }
            val hovered by pinInteraction.collectIsHoveredAsState()
            LaunchedEffect(hovered) { if (hovered) openAuthor?.invoke(pin.author) }
            Text("Pinned by ${if (pin.author.id == (state.account?.id ?: state.chatAuthorId)) "you" else pin.author.name}", Modifier.padding(start = 62.dp, end = 18.dp)
                .heightIn(min = 44.dp).wrapContentHeight()
                .hoverable(pinInteraction)
                .clip(MaterialTheme.shapes.small).combinedClickable(enabled = openAuthor != null, role = Role.Button, onClick = { openAuthor?.invoke(pin.author) }, onLongClick = { openAuthor?.invoke(pin.author) })
                .semantics { contentDescription = "Open profile for ${pin.author.name}" },
                color = TextMuted, fontSize = 10.sp, fontWeight = FontWeight.Bold)
        }
        if (inPins) Text(fullDateLabel(message.createdAt), Modifier.padding(start = 62.dp, end = 18.dp), color = TextMuted, fontSize = 10.sp)
        message.replyTo?.takeIf { !deleted }?.let { reference ->
            // A deleted original has nothing to show, so its quote does not open it.
            ReplyContext(reference, state, message.clientMessageId, openReference?.takeIf { !reference.deleted }?.let { open -> { open(reference) } })
        }
        // A grouped or join row stays a full-width long-press target, but drops the 48dp minimum so it stays compact.
        Box(Modifier.heightIn(min = if (grouped || join) 0.dp else 48.dp).combinedClickable(
            interactionSource = interaction,
            indication = null,
            onClick = { openMessage?.invoke() },
            onLongClick = { openActions(message) },
            onLongClickLabel = "Message actions for ${message.author.name}",
        )) {
            if (join) {
                JoinMessageRow(message, openAuthor)
            } else {
                // Captures the directory, not the whole row state, so other row-state changes keep the same label lambda.
                val directory = state.directory
                val mentionLabel = remember(directory) {
                    { mention: MessageMention -> mentionCard(mention.id, mention.username.orEmpty(), directory).title }
                }
                MessageRow(message, state, onAttachmentFailed, openMention, mentionLabel, openAuthor, grouped) { if (message.forward == null) openHistory(message) }
            }
        }
        // A team mention (`@feedback`, `@admin`, …): the server told the Caper team, who can read and reply here.
        if (!deleted && notifiesCaperTeam(message.content)) Text(CAPER_TEAM_NOTIFIED, Modifier.padding(start = 62.dp, end = 18.dp, bottom = 2.dp), color = TextMuted, fontSize = 11.sp)
        if (!deleted && message.forward != null) Box(Modifier.combinedClickable(
            onClick = { openConversation(message) },
            onLongClick = { openActions(message) },
            onLongClickLabel = "Message actions for ${message.author.name}",
        )) { ForwardCard(message, state, onAttachmentFailed) { openConversation(message) } }
        if (!deleted && message.reactions.isNotEmpty()) FlowRow(Modifier.padding(start = 62.dp, end = 18.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            message.reactions.forEach { reaction ->
                val selected = own != null && own in reaction.authorIds
                ReactionChip(
                    // Removing your own reaction is always allowed; adding one needs Add reactions.
                    reaction, selected, canReact && (selected || state.canAddReactions),
                    toggle = { Haptics.tap(view); setReaction(message.id, reaction.emoji, !selected) },
                    showReactors = { openReactors(message, reaction.emoji) },
                )
            }
            if (canReact && state.canAddReactions) {
                LabelTooltip("Add reaction") {
                    val interactions = remember { MutableInteractionSource() }
                    IconButton({ openPicker(message) }, modifier = Modifier.size(48.dp), interactionSource = interactions) {
                        Icon(painterResource(R.drawable.lucide_smile_plus), "Add reaction", Modifier.size(18.dp).iconMotion(IconMotion.Emoji, interactions), tint = TextMuted)
                    }
                }
            }
        }
        state.reactionErrors[message.id].orEmpty().forEach { save ->
            Column(Modifier.padding(start = 62.dp, end = 18.dp, top = 4.dp)) {
                Text(save.error ?: "Reaction could not be saved.", color = ErrorText, fontSize = 11.sp)
                Row {
                    TextButton({ retryReaction(message.id, save.emoji) }, enabled = canReact, modifier = Modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Retry") }
                    TextButton({ dismissReactionError(message.id, save.emoji) }, modifier = Modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Dismiss") }
                }
            }
        }
        state.pinSaves[message.id]?.takeIf { it.error != null }?.let { save ->
            Row(Modifier.padding(start = 62.dp, end = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(save.error ?: "Pin could not be saved.", Modifier.weight(1f), color = ErrorText, fontSize = 11.sp)
                TextButton({ retryPin(message.id) }, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Retry") }
                TextButton({ dismissPinError(message.id) }, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Dismiss") }
            }
        }
    }
}

/**
 * A DM call record: a compact system row (phone glyph, one line, the time) with no avatar,
 * actions or long-press sheet. Text and colours follow `data/CallRecords.kt`.
 */
@Composable private fun CallRecordRow(message: ChatMessage, call: MessageCall, state: MessageRowState, inPins: Boolean) {
    val hour24 = rememberHour24()
    val line = remember(call, message.author.name, message.author.id, state.chatAuthorId, state.account?.id, message.createdAt) {
        callRecordLine(call, message.author.name, message.author.id, state.chatAuthorId ?: state.account?.id, message.createdAt)
    }
    val time = timeLabel(message.createdAt, hour24)
    val tint = when (line.tone) {
        CallRecordTone.LIVE -> VoiceSessionGreen
        CallRecordTone.ENDED -> TextMuted
        CallRecordTone.MISSED -> ErrorText
    }
    Row(
        Modifier.fillMaxWidth().padding(top = if (inPins) 0.dp else 12.dp).heightIn(min = 32.dp)
            .padding(start = 18.dp, end = 18.dp, top = 4.dp, bottom = 4.dp)
            .clearAndSetSemantics { contentDescription = listOf(line.sentence, time).filter { it.isNotEmpty() }.joinToString(", ") },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The DM call button's phone, in the avatar column.
        Box(Modifier.width(34.dp), contentAlignment = Alignment.Center) {
            Icon(painterResource(R.drawable.lucide_phone), null, Modifier.size(16.dp), tint = tint)
        }
        Spacer(Modifier.width(10.dp))
        Text(buildAnnotatedString {
            withStyle(SpanStyle(color = TextMuted)) { append(line.before) }
            withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(line.name) }
            withStyle(SpanStyle(color = TextMuted)) { append(line.after) }
            if (time.isNotEmpty()) withStyle(SpanStyle(color = TextMuted, fontSize = 10.sp)) { append("  "); append(time) }
        }, fontSize = 14.sp, lineHeight = 21.sp)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun MessageActionsSheet(
    message: ChatMessage,
    state: AppUiState,
    onDismiss: () -> Unit,
    setReaction: (String, String, Boolean) -> Unit,
    openPicker: () -> Unit,
    setPin: (String, Boolean) -> Unit = { _, _ -> },
    onReply: (() -> Unit)? = null,
    onPrefetchThread: (() -> Unit)? = null,
    onReplyMessage: (() -> Unit)? = null,
    forward: () -> Unit = {},
    onEdit: (() -> Unit)? = null,
    onHistory: (() -> Unit)? = null,
    /** Opens who reacted, shown while the message has reactions. */
    onViewReactions: (() -> Unit)? = null,
    blockLabel: String? = null,
    onBlock: () -> Unit = {},
    /** Asks to confirm deleting; null unless the viewer may delete it. */
    onDelete: (() -> Unit)? = null,
    /** Moves the read position to just before this message; null when not offered. */
    onMarkUnread: (() -> Unit)? = null,
) {
    // Call records offer no actions.
    if (message.call != null) { LaunchedEffect(message.id) { onDismiss() }; return }
    val threadAvailable = onReply != null && (message.deletedAt == null || (message.thread?.replyCount ?: 0) > 0 || message.threadRootId != null)
    LaunchedEffect(message.id, threadAvailable) { if (threadAvailable) onPrefetchThread?.invoke() }
    val context = LocalContext.current
    val view = LocalView.current
    val clipboard = context.getSystemService(ClipboardManager::class.java)
    val uriHandler = LocalUriHandler.current
    // Include both a forwarding note and its visible original, but never deleted text.
    val links = if (message.deletedAt != null) emptyList() else
        listOfNotNull(message, message.forward?.message).filter { it.deletedAt == null }.flatMap { linkedMessage ->
            val text = linkedMessage.content.text
            messageLinkRanges(text, highlightedMentions(text, linkedMessage.content.mentions).map { it.start until it.end })
                .map { link -> text.substring(link.start, link.end) to link.href }
        }.distinct()
    val own = state.chatAuthorId ?: state.account?.id
    // A deleted message keeps only its thread and its ID.
    val deleted = message.deletedAt != null
    val canReact = state.canParticipate && own != null && !deleted && state.channelAllows(Permission.ADD_REACTIONS)
    val canPin = state.canParticipate && own != null && !deleted && state.channelAllows(Permission.PIN_MESSAGES)
    // Web confirms "Text copied." and similar; Android 13+ shows its own clipboard confirmation.
    fun copy(label: String, value: String, confirmation: String) {
        val copied = runCatching { clipboard.setPrimaryClip(ClipData.newPlainText(label, value)) }.isSuccess
        if (copied) Haptics.tap(view)
        if (!copied) android.widget.Toast.makeText(context, "Couldn’t copy. Try again.", android.widget.Toast.LENGTH_SHORT).show()
        else if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.TIRAMISU) android.widget.Toast.makeText(context, confirmation, android.widget.Toast.LENGTH_SHORT).show()
        onDismiss()
    }
    // Opens fully, and scrolls when the actions outgrow a short or landscape screen.
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = SurfaceRaised, contentColor = Text) {
        Column(Modifier.fillMaxWidth().swipeCancelsPresses().verticalScroll(rememberScrollState()).padding(start = 18.dp, end = 18.dp, bottom = 24.dp).semantics { paneTitle = "Message actions" }, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Message actions", Modifier.semantics { heading() }, fontWeight = FontWeight.Bold, fontSize = 16.sp)
            if (canReact) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    (state.account?.quickReactionList() ?: DEFAULT_QUICK_REACTIONS).forEach { emoji ->
                        val selected = message.reactions.firstOrNull { it.emoji == emoji }?.authorIds?.contains(own) == true
                        IconButton(
                            onClick = { Haptics.tap(view); setReaction(message.id, emoji, !selected); onDismiss() },
                            enabled = canReact,
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp).background(if (selected) TerracottaWash else Color.Transparent, MaterialTheme.shapes.small).semantics {
                                this.selected = selected
                                contentDescription = "React with $emoji"
                            },
                        ) { EmojiImage(emoji, null, Modifier.size(24.dp)) }
                    }
                    // The weight goes on a Box the Row measures directly: a tooltip can nest its modifier
                    // inside its own wrapper, where the Row never sees the weight and this button fills the row.
                    Box(Modifier.weight(1f)) {
                        LabelTooltip("Add reaction", Modifier.fillMaxWidth()) {
                            val interactions = remember { MutableInteractionSource() }
                            IconButton(openPicker, enabled = canReact, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp), interactionSource = interactions) {
                                Icon(painterResource(R.drawable.lucide_smile_plus), "Add reaction", Modifier.size(18.dp).iconMotion(IconMotion.Emoji, interactions), tint = TextMuted)
                            }
                        }
                    }
                }
            }
            Surface(shape = CardShape, color = Surface) {
                Column {
                    // Web's order: replies, forward, edit, history, reactions, pin, then copy and block.
                    if (!deleted) onReplyMessage?.let { SheetAction("Reply", icon = R.drawable.lucide_reply, onClick = it); HorizontalDivider(color = Border) }
                    if (!deleted || (message.thread?.replyCount ?: 0) > 0 || message.threadRootId != null) {
                        onReply?.let { SheetAction("Reply in thread", icon = R.drawable.lucide_thread, onClick = it); HorizontalDivider(color = Border) }
                    }
                    if (!deleted && state.account != null && (message.forward == null || message.forward.message != null)) {
                        SheetAction("Forward message", icon = R.drawable.lucide_forward, onClick = forward)
                        HorizontalDivider(color = Border)
                    }
                    if (!deleted) onEdit?.let { SheetAction("Edit message", icon = R.drawable.lucide_pencil, onClick = it); HorizontalDivider(color = Border) }
                    if (!deleted && message.forward == null && message.revision > 1) onHistory?.let { SheetAction("Message history", icon = R.drawable.lucide_history, onClick = it); HorizontalDivider(color = Border) }
                    // Web, Apple and desktop: who reacted, from the first reaction's tab.
                    if (!deleted && message.reactions.isNotEmpty()) onViewReactions?.let { SheetAction("View reactions", icon = R.drawable.lucide_users, onClick = it); HorizontalDivider(color = Border) }
                    if (canPin) {
                        val saving = state.pinSaves[message.id]?.saving == true
                        SheetAction(if (saving) "Saving…" else if (message.pin == null) "Pin message" else "Unpin message", enabled = !saving,
                            icon = if (message.pin == null) R.drawable.lucide_pin else R.drawable.lucide_pin_off) { setPin(message.id, message.pin == null) }
                        HorizontalDivider(color = Border)
                    }
                    // An attachment-only message has no text to copy.
                    links.forEach { (label, href) ->
                        SheetAction("Open link: $label", icon = R.drawable.lucide_external_link) { openExternalLink(uriHandler, href); onDismiss() }
                        SheetAction("Copy link: $label", icon = R.drawable.lucide_link) { copy("Link", href, "Link copied.") }
                        HorizontalDivider(color = Border)
                    }
                    if (message.content.text.isNotBlank()) {
                        SheetAction("Copy text", icon = R.drawable.lucide_copy) { copy("Message text", message.content.text, "Text copied.") }
                        HorizontalDivider(color = Border)
                    }
                    SheetAction("Copy link", icon = R.drawable.lucide_link) { copy("Message link", chat.caper.android.data.messageLinkUrl(message.channelId, message.id), "Link copied.") }
                    if (!deleted) onMarkUnread?.let { HorizontalDivider(color = Border); SheetAction("Mark unread", icon = R.drawable.lucide_eye_off) { onDismiss(); it() } }
                    blockLabel?.let { label ->
                        HorizontalDivider(color = Border)
                        SheetAction(label, if (label.startsWith("Block")) ErrorText else Text, icon = R.drawable.lucide_ban, onClick = onBlock)
                    }
                    if (!deleted) onDelete?.let {
                        HorizontalDivider(color = Border)
                        SheetAction("Delete message", ErrorText, icon = R.drawable.lucide_trash_2, onClick = it)
                    }
                }
            }
        }
    }
}

/**
 * One item of the message actions list: neutral like its siblings, and pressed edge to edge (the
 * list's rounded corners clip it) rather than as a pill inside the row.
 */
@Composable private fun SheetAction(label: String, color: Color = Text, enabled: Boolean = true, icon: Int, onClick: () -> Unit) {
  val interactions = remember { MutableInteractionSource() }
  TextButton(
    onClick, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = enabled, shape = RectangleShape,
    colors = ButtonDefaults.textButtonColors(contentColor = color), interactionSource = interactions,
  ) {
    // Muted like menu icons; a destructive action's icon takes its red. Every action has one, so labels line up.
    Icon(painterResource(icon), contentDescription = null, Modifier.size(18.dp).iconMotion(iconMotionOf(icon), interactions), tint = if (color == Text) TextMuted else LocalContentColor.current)
    Spacer(Modifier.width(12.dp))
    Text(label, Modifier.fillMaxWidth())
  }
}

@Composable private fun PinnedMessages(state: AppUiState, viewModel: CaperViewModel, modifier: Modifier, close: () -> Unit) {
    val view = LocalView.current
    var conversationTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var deleteTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var historyTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var actionTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var pickerTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var forwardTarget by remember { mutableStateOf<ChatMessage?>(null) }
    var reactorsTarget by remember { mutableStateOf<Pair<String, String>?>(null) }
    var pinnerTarget by remember { mutableStateOf<ChatAuthor?>(null) }
    LaunchedEffect(state.account?.id, state.selectedChannel?.id, state.selectedDirectId) { conversationTarget = null; deleteTarget = null; historyTarget = null; pinnerTarget = null }
    val rowState = rememberMessageRowState(state)
    // Each pin is its own card: a gap keeps their washes from running together.
    LazyColumn(modifier.fillMaxWidth(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        state.messageContextError?.let { error -> item { Text(error, Modifier.padding(horizontal = 18.dp, vertical = 8.dp), color = ErrorText) } }
        if (state.displayedPins.isEmpty()) item {
            Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SquishyCaperMascot(size = 120.dp, onReportSquishes = viewModel::reportSquishes)
                Text("No pinned messages.", color = TextMuted, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            }
        }
        items(state.displayedPins, key = { "pin:${it.id}" }, contentType = { "pin" }) { message ->
            val goToMessage: () -> Unit = {
                if (!state.loadingMessageContext) {
                    pinnerTarget = null
                    viewModel.goToMessage(message, onLoaded = close)
                }
            }
            Column(Modifier.clip(MaterialTheme.shapes.small).background(PinGoldWash).drawBehind {
                val edge = 3.dp.toPx()
                val leftX = if (layoutDirection == LayoutDirection.Rtl) size.width - edge else 0f
                drawRect(PinGold, topLeft = Offset(leftX, 0f), size = Size(edge, size.height))
            }) {
                ReactionMessageRow(message, rowState, viewModel::setReaction, viewModel::retryReaction, viewModel::dismissReactionError,
                    openReactors = { target, emoji -> reactorsTarget = target.id to emoji }, openActions = { actionTarget = it },
                    openPicker = { pickerTarget = it },
                    inPins = true, openMessage = goToMessage,
                    openAuthor = { pinnerTarget = it },
                    openConversation = { target -> viewModel.openForwardedConversation(target, { conversationTarget = target }, close) }, openHistory = { historyTarget = it },
                    openReference = { reference -> viewModel.goToMessage(message.copy(id = reference.id, threadRootId = reference.threadRootId), onLoaded = close) },
                    retryPin = viewModel::retryPin, dismissPinError = viewModel::dismissPinError,
                    onAttachmentFailed = viewModel::reportAttachmentFailure)
                Row(Modifier.fillMaxWidth().padding(start = 8.dp, end = 18.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    LabelTooltip("More") {
                        val interactions = remember { MutableInteractionSource() }
                        IconButton({ actionTarget = message }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_ellipsis), "Message actions for ${message.author.name}", Modifier.iconMotion(IconMotion.More, interactions), tint = TextMuted) } }
                    Spacer(Modifier.weight(1f))
                    OutlinedButton(goToMessage, Modifier.heightIn(min = 44.dp), enabled = !state.loadingMessageContext, shape = MaterialTheme.shapes.small,
                        border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) {
                        Text(if (state.loadingMessageContext) "Loading message…" else "Go to message")
                        Spacer(Modifier.width(6.dp))
                        Icon(painterResource(R.drawable.lucide_arrow_right), null, Modifier.size(14.dp))
                    }
                }
            }
        }
    }
    pinnerTarget?.let { author ->
        val card = authorCard(author, state)
        key(author.id) {
            MentionCardSheet(card, { done, failed -> card.username?.let { viewModel.messageMentioned(card.id, it, { pinnerTarget = null; close(); done() }, failed) } }, state = state, viewModel = viewModel,
                onMessageSent = { pinnerTarget = null; close() }) { pinnerTarget = null }
        }
    }
    actionTarget?.let { target ->
        val current = state.pinnedMessages.find { it.id == target.id } ?: target
        MessageActionsSheet(current, state, onDismiss = { actionTarget = null }, setReaction = viewModel::setReaction,
            openPicker = { actionTarget = null; pickerTarget = current },
            setPin = { id, active -> actionTarget = null; viewModel.setPin(id, active) },
            onReply = { actionTarget = null; close(); viewModel.replyInThread(current) },
            onPrefetchThread = { viewModel.prefetchThread(current.threadRootId ?: current.id) },
            onReplyMessage = { actionTarget = null; close(); viewModel.replyTo(current) },
            forward = { actionTarget = null; forwardTarget = current },
            onEdit = if (viewModel.canEdit(current)) ({ actionTarget = null; close(); viewModel.startEditing(current) }) else null,
            onDelete = if (viewModel.canDelete(current)) ({ actionTarget = null; deleteTarget = current }) else null,
            onHistory = { actionTarget = null; historyTarget = current },
            onViewReactions = { current.reactions.firstOrNull()?.let { reactorsTarget = current.id to it.emoji }; actionTarget = null })
    }
    pickerTarget?.let { target -> EmojiPicker({ pickerTarget = null }, reactions = viewModel, spaceId = state.conversationSpaceId) { emoji -> pickerTarget = null; Haptics.tap(view); viewModel.setReaction(target.id, emoji, true) } }
    forwardTarget?.let { target -> key(target.id) { ForwardPickerSheet(target, viewModel) { forwardTarget = null } } }
    reactorsTarget?.let { (id, emoji) ->
        state.pinnedMessages.find { it.id == id }?.let { current ->
            ReactorsSheet(current, emoji, state.chatAuthorId ?: state.account?.id, state.account, viewModel::reactors, state.profileRevision) { reactorsTarget = null }
        }
    }
    conversationTarget?.let { target ->
        state.displayedPins.firstOrNull { it.id == target.id && it.deletedAt == null && it.forward?.message != null }?.let { current ->
            key(target.id) { ForwardConversationSheet(current, viewModel) { conversationTarget = null } }
        }
    }
    deleteTarget?.let { target -> key(target.id) { DeleteMessageDialog(target, viewModel) { deleteTarget = null } } }
    historyTarget?.let { target ->
        val current = state.pinnedMessages.find { it.id == target.id } ?: target
        if (current.deletedAt == null) MessageHistoryDialog(current, viewModel) { historyTarget = null }
        else LaunchedEffect(target.id) { historyTarget = null }
    }
}

private val emojiPickerCategories = listOf(
    Triple("smileys_people", "Smileys & people", R.drawable.lucide_smile),
    Triple("animals_nature", "Animals & nature", R.drawable.lucide_paw_print),
    Triple("food_drink", "Food & drink", R.drawable.lucide_utensils),
    Triple("travel_places", "Travel & places", R.drawable.lucide_plane),
    Triple("activities", "Activities", R.drawable.lucide_trophy),
    Triple("objects", "Objects", R.drawable.lucide_lightbulb),
    Triple("symbols", "Symbols", R.drawable.lucide_hash),
    Triple("flags", "Flags", R.drawable.lucide_flag),
)
/**
 * Picker order approximating web's: smileys (the emoticon block, then other faces) before people, then the other
 * categories with flags last. The catalog itself is in code point order; sorting is stable within each group.
 */
internal val emojiPickerOrder: Comparator<EmojiEntry> = chat.caper.android.ui.emojiPickerEntryOrder

/** [reactions]: a reaction picker, which also offers your spaces' custom emoji and Add emoji. Message text stays standard. */
/** [spaceId]: the message's space, where Add emoji adds when you may. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun EmojiPicker(onDismiss: () -> Unit, title: String = "Add reaction", reactions: CaperViewModel? = null, spaceId: String? = null, select: (String) -> Unit) {
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = SurfaceRaised,
        contentColor = Text,
    ) {
        Box(Modifier.swipeCancelsPresses().fillMaxWidth().fillMaxHeight(0.88f).navigationBarsPadding().imePadding().semantics { paneTitle = title }) {
            EmojiPickerContent(onDismiss, title, reactions, spaceId, autoFocus = true, showClose = true, select = select)
        }
    }
}

/** One picker cell: a standard emoji, or a space's custom emoji. */
private class PickerChoice(val key: String, val entry: EmojiEntry?, val custom: CustomEmoji?)

@Composable internal fun EmojiPickerContent(
    onDismiss: () -> Unit,
    title: String = "Insert emoji",
    reactions: CaperViewModel? = null,
    spaceId: String? = null,
    autoFocus: Boolean = false,
    showClose: Boolean = false,
    select: (String) -> Unit,
) {
    val context = LocalContext.current
    // Picker order, as on web: smileys and people first, flags last (precomputed off Main during catalog load).
    val catalog by produceState(initialValue = remember { EmojiArtwork.pickerCatalogIfLoaded() ?: emptyList() }, context) {
        if (value.isEmpty()) {
            value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                EmojiArtwork.pickerCatalog(context)
            }
        }
    }
    var query by rememberSaveable { mutableStateOf("") }
    var category by rememberSaveable { mutableStateOf(emojiPickerCategories.first().first) }
    var adding by remember { mutableStateOf(false) }
    val searchFocus = remember { FocusRequester() }
    val searchInteractions = remember { MutableInteractionSource() }
    val searchFocused by searchInteractions.collectIsFocusedAsState()
    LaunchedEffect(autoFocus) { if (autoFocus) searchFocus.requestFocus() }
    // Show the last list at once and refresh it each time a reaction picker opens; a failure leaves none.
    val emojiSpacesFlow = remember(reactions) { reactions?.state?.map { it.emojiSpaces }?.distinctUntilChanged() }
    val emojiSpaces = emojiSpacesFlow?.collectAsStateWithLifecycle(initialValue = reactions?.state?.value?.emojiSpaces ?: emptyList())?.value
    if (reactions != null) LaunchedEffect(Unit) { reactions.loadEmojiSpaces() }
    val spaces = emojiSpaces.orEmpty().filter { it.emojis.isNotEmpty() && (it.emojiSharing || (spaceId != null && it.id == spaceId)) }
    val creatable = emojiSpaces.orEmpty().filter { it.canCreate && (it.emojiSharing || (spaceId != null && it.id == spaceId)) }
    val canAdd = reactions != null && creatable.isNotEmpty()
    val space = spaces.firstOrNull { "space:${it.id}" == category }
    // A space whose emoji were all removed falls back to the first category.
    val current = if (space != null || emojiPickerCategories.any { it.first == category }) category else emojiPickerCategories.first().first
    val grid = rememberLazyGridState()
    LaunchedEffect(current, query) { grid.scrollToItem(0) }
    val needle = query.trim().lowercase(Locale.ROOT)
    var semanticCustomIds by remember { mutableStateOf<List<String>>(emptyList()) }
    LaunchedEffect(needle, reactions, spaceId, spaces.isNotEmpty()) {
        if (reactions == null || spaces.isEmpty() || needle.length < 2) {
            semanticCustomIds = emptyList()
            return@LaunchedEffect
        }
        delay(200)
        semanticCustomIds = reactions.searchCustomEmojis(needle, spaceId)
    }
    val shown = remember(needle, current, catalog, spaces, semanticCustomIds) {
        val allCustom = spaces.flatMap { item -> item.emojis.map { item.id to it } }
        val custom = if (needle.isEmpty()) {
            allCustom
                .filter { (sid, _) -> "space:$sid" == current }
                .map { (_, emoji) -> PickerChoice(customEmojiKey(emoji.id), null, emoji) }
                .distinctBy { it.key }
        } else {
            val lexical = allCustom
                .filter { (_, emoji) -> customEmojiMatches(emoji.name, needle) }
                .map { (_, emoji) -> emoji }
            val byId = allCustom.associate { (_, emoji) -> emoji.id to emoji }
            val seen = HashSet<String>()
            buildList {
                for (emoji in lexical) {
                    if (seen.add(emoji.id)) add(PickerChoice(customEmojiKey(emoji.id), null, emoji))
                }
                for (id in semanticCustomIds) {
                    val emoji = byId[id] ?: continue
                    if (seen.add(emoji.id)) add(PickerChoice(customEmojiKey(emoji.id), null, emoji))
                }
            }
        }
        val standard = when {
            needle.isNotEmpty() -> catalog.filter { it.searchName.contains(needle) || it.searchKeywords.contains(needle) || it.searchCategory.contains(needle) }
            current.startsWith("space:") -> emptyList()
            else -> catalog.filter { it.category == current }
        }.map { PickerChoice(it.id, it, null) }
        custom + standard
    }
    Column(Modifier.fillMaxSize().background(SurfaceRaised)) {
        // Top search bar (search-first): recessed Blackout well + compact circular Close button.
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                Modifier.weight(1f).heightIn(min = 42.dp).clip(RoundedCornerShape(RadiusControl)).background(Blackout)
                    .border(1.dp, if (searchFocused) TerracottaBright else BorderSubtle, RoundedCornerShape(RadiusControl))
                    .padding(horizontal = 11.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(painterResource(R.drawable.lucide_search), null, Modifier.size(16.dp), tint = TextMuted)
                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                    if (query.isEmpty()) Text("Search emoji", color = TextMuted, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    BasicTextField(
                        value = query,
                        onValueChange = { query = it },
                        singleLine = true,
                        interactionSource = searchInteractions,
                        textStyle = LocalTextStyle.current.copy(color = Text, fontSize = 14.sp),
                        cursorBrush = SolidColor(TerracottaBright),
                        modifier = Modifier.fillMaxWidth().focusRequester(searchFocus).semantics { contentDescription = "Search emoji" },
                    )
                }
                if (query.isNotEmpty()) {
                    Box(
                        Modifier.size(22.dp).clip(CircleShape).background(Border)
                            .clickable(role = Role.Button, onClickLabel = "Clear search") { query = "" },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(painterResource(R.drawable.lucide_x), "Clear search", Modifier.size(12.dp), tint = Text)
                    }
                }
            }
            if (showClose) {
                Box(
                    Modifier.size(38.dp).clip(CircleShape).background(BorderSubtle)
                        .border(1.dp, BorderSubtle, CircleShape)
                        .clickable(role = Role.Button, onClickLabel = "Close", onClick = onDismiss),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(painterResource(R.drawable.lucide_x), "Close", Modifier.size(16.dp), tint = TextMuted)
                }
            }
        }
        // Middle recessed grid canvas.
        HorizontalDivider(color = BorderSubtle)
        Column(Modifier.weight(1f).fillMaxWidth().background(SurfaceConversation)) {
            Row(
                Modifier.fillMaxWidth().padding(start = 14.dp, end = 12.dp, top = 8.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    when {
                        query.isNotBlank() -> "Search results"
                        space != null -> space.name
                        else -> emojiPickerCategories.first { it.first == current }.second
                    },
                    color = TextMuted,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (canAdd && query.isBlank() && space != null) {
                    Row(
                        Modifier.clip(CircleShape).background(SurfaceRaised).border(1.dp, BorderSubtle, CircleShape)
                            .clickable(role = Role.Button) { adding = true }
                            .padding(horizontal = 10.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(13.dp), tint = Text)
                        Text("Add emoji", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Text)
                    }
                }
            }
            if (shown.isEmpty()) {
                Column(
                    Modifier.fillMaxWidth().weight(1f).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
                ) {
                    Text("No emoji found.", color = TextMuted, fontSize = 13.sp)
                    if (canAdd) {
                        Row(
                            Modifier.clip(CircleShape).background(SurfaceRaised).border(1.dp, BorderSubtle, CircleShape)
                                .clickable(role = Role.Button) { adding = true }
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                        ) {
                            Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(14.dp), tint = Text)
                            Text("Add emoji", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Text)
                        }
                    }
                }
            } else {
                LazyVerticalGrid(
                    GridCells.Adaptive(46.dp),
                    state = grid,
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    modifier = Modifier.weight(1f).fillMaxWidth(),
                ) {
                    gridItems(shown, key = { it.key }, contentType = { if (it.custom != null) "custom" else "standard" }) { choice ->
                        val custom = choice.custom
                        if (custom != null) IconButton({ select(choice.key) }, Modifier.sizeIn(minWidth = 46.dp, minHeight = 46.dp).semantics { contentDescription = customEmojiLabel(custom) }) {
                            ReactionEmoji(choice.key, custom, 30.dp)
                        } else {
                            val entry = checkNotNull(choice.entry)
                            IconButton({ select(entry.emoji) }, Modifier.sizeIn(minWidth = 46.dp, minHeight = 46.dp).semantics { contentDescription = entry.name }) { EmojiImage(entry.emoji, null, Modifier.size(30.dp)) }
                        }
                    }
                }
            }
        }
        // Bottom compact monochrome Lucide category dock riding above the keyboard.
        HorizontalDivider(color = BorderSubtle)
        Box(Modifier.fillMaxWidth().background(SurfaceRaised).padding(horizontal = 10.dp, vertical = 7.dp)) {
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp)).background(Blackout)
                    .border(1.dp, BorderSubtle, RoundedCornerShape(11.dp))
                    .horizontalScroll(rememberScrollState())
                    .padding(3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                emojiPickerCategories.forEach { (id, name, icon) ->
                    val active = query.isBlank() && current == id
                    Box(
                        Modifier.size(width = 36.dp, height = 34.dp).clip(RoundedCornerShape(RadiusItem))
                            .background(if (active) SurfaceComposer else Color.Transparent)
                            .clickable(role = Role.Tab) { category = id; query = "" }
                            .semantics { contentDescription = name; selected = active },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(painterResource(icon), null, Modifier.size(16.dp), tint = if (active) Text else TextMuted)
                        if (active) Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 2.dp).width(12.dp).height(2.dp).clip(CircleShape).background(TerracottaBright))
                    }
                }
                if (spaces.isNotEmpty() || canAdd) {
                    Box(Modifier.padding(horizontal = 3.dp).width(1.dp).height(16.dp).background(BorderSubtle))
                }
                // Each of your spaces with emoji, after the standard categories, by its icon or initial.
                spaces.forEach { item ->
                    val active = query.isBlank() && current == "space:${item.id}"
                    Box(
                        Modifier.size(width = 36.dp, height = 34.dp).clip(RoundedCornerShape(RadiusItem))
                            .background(if (active) SurfaceComposer else Color.Transparent)
                            .clickable(role = Role.Tab) { category = "space:${item.id}"; query = "" }
                            .semantics { contentDescription = item.name; selected = active },
                        contentAlignment = Alignment.Center,
                    ) {
                        EmojiSpaceTab(item.name, item.iconAsset, item.iconUrl, size = 20.dp)
                        if (active) Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 2.dp).width(12.dp).height(2.dp).clip(CircleShape).background(TerracottaBright))
                    }
                }
                if (canAdd) {
                    Box(
                        Modifier.padding(start = 2.dp).size(width = 34.dp, height = 34.dp).clip(RoundedCornerShape(RadiusItem))
                            .background(TerracottaDark)
                            .border(1.dp, TerracottaBorder, RoundedCornerShape(RadiusItem))
                            .clickable(role = Role.Button) { adding = true }
                            .semantics { contentDescription = "Add emoji" },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(16.dp), tint = TerracottaLight)
                    }
                }
            }
        }
    }
    if (adding && reactions != null) {
        // The message's space first, then the one whose emoji show.
        val target = listOfNotNull(spaceId, space?.id).firstOrNull { id -> creatable.any { it.id == id } }
            ?: creatable.singleOrNull()?.id
        AddEmojiDialog(reactions, target) { adding = false }
    }
}
@Composable private fun ReplyContext(reference: MessageReply, state: MessageRowState, motionKey: String, onOpen: (() -> Unit)? = null) {
    val hidden = reference.author.id in state.blockedIds && reference.author.id != (state.chatAuthorId ?: state.account?.id)
    val text = if (reference.deleted) DELETED_REPLY else (reference.fullText ?: reference.text).ifEmpty { VoiceMessages.excerptLabel(reference.attachments, reference.hasAttachments) }
    val quoted = remember(text, reference.mentions, reference.deleted) { quotedText(text, if (reference.deleted) emptyList() else reference.mentions) }
    var expanded by rememberSaveable(reference.id, hidden) { mutableStateOf(false) }
    var clipped by remember(reference.id, hidden, text) { mutableStateOf(false) }
    val still = reducedMotion()
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current.density
    val canExpand = !hidden && !reference.deleted && (expanded || clipped)
    // The reply's hanging thread (Rope.kt), fed the row's height on screen each frame.
    // A plain holder: the draw phase creates it, which must not invalidate that draw.
    val dangle = remember(motionKey) { arrayOfNulls<Rope.Dangle>(1) }
    val screenY = remember(motionKey) { FloatArray(1) }
    var frame by remember(motionKey) { mutableIntStateOf(0) }
    val motion = remember(motionKey) { arrayOfNulls<Job>(1) }
    // The heading row grows with the text size; the upper cup follows its avatar's centre.
    var headingHeight by remember { mutableIntStateOf(0) }
    val ropePath = remember(motionKey) { Path() }
    DisposableEffect(motionKey, hidden, still) {
        onDispose { motion[0]?.cancel(); motion[0] = null }
    }
    val action = if (onOpen == null || reference.deleted) Modifier else Modifier.clickable(role = Role.Button, onClickLabel = "View original message", onClick = onOpen)
    Column(Modifier.fillMaxWidth().onGloballyPositioned { coordinates ->
        screenY[0] = coordinates.positionInWindow().y / density
        val current = dangle[0]
        if (!hidden && !still && current != null && motion[0]?.isActive != true && current.tick(screenY[0].toDouble(), 1.0 / 60.0, true)) {
            motion[0] = scope.launch {
                var previousTime = withFrameNanos { it }
                while (isActive) {
                    val time = withFrameNanos { it }
                    val dt = (time - previousTime) / 1_000_000_000.0
                    previousTime = time
                    val more = current.tick(screenY[0].toDouble(), dt, !still)
                    frame++
                    if (!more) break
                }
            }
        }
    }.drawWithContent {
        drawContent()
        if (hidden || headingHeight <= 0) return@drawWithContent
        // Each cup's mouth meets its avatar's left edge at the avatar's vertical centre: the quoted author's 16dp
        // avatar opens the heading row, inside the card (62dp, as the text column) and its 10dp padding, below the
        // 9dp top and 6dp padding; the replying author's 34dp avatar sits 4dp below this context, 18dp in.
        val sourceX = 72.dp.toPx(); val sourceY = 15.dp.toPx() + headingHeight.toFloat() / 2
        val targetX = 18.dp.toPx(); val bottom = size.height + 21.dp.toPx()
        // Row-local dp, so scrolling moves the frame, not the anchors.
        val anchors = Rope.Anchors(
            Rope.Point(sourceX / density.toDouble(), sourceY / density.toDouble()), 8.0,
            Rope.Point(targetX / density.toDouble(), bottom / density.toDouble()), 17.0,
        )
        val current = dangle[0]?.takeIf { it.anchors == anchors } ?: Rope.Dangle(motionKey, anchors).also { dangle[0] = it }
        frame // Redraw each simulated frame.
        val thread = current.thread
        ropePath.rewind()
        ropePath.moveTo(thread.x[0].toFloat() * density, thread.y[0].toFloat() * density)
        for (i in 1 until Rope.SEGMENTS) {
            val px = thread.x[i].toFloat() * density; val py = thread.y[i].toFloat() * density
            val nx = thread.x[i + 1].toFloat() * density; val ny = thread.y[i + 1].toFloat() * density
            ropePath.quadraticTo(px, py, (px + nx) / 2, (py + ny) / 2)
        }
        ropePath.lineTo(thread.x[Rope.SEGMENTS].toFloat() * density, thread.y[Rope.SEGMENTS].toFloat() * density)
        // Tin-can red, like the cups' metal: artwork, not a theme colour.
        drawPath(ropePath, Color(0xFFD9363E).copy(alpha = 0.85f), style = Stroke(1.1.dp.toPx(), cap = StrokeCap.Round))
        val degrees = 180f / kotlin.math.PI.toFloat()
        replySocket(Offset(sourceX, sourceY), current.sourceTurn.toFloat() * degrees)
        replySocket(Offset(targetX, bottom), current.targetTurn.toFloat() * degrees)
    }.padding(start = 62.dp, end = 18.dp, top = 9.dp, bottom = 2.dp)) {
        Surface(color = MaterialTheme.colorScheme.surface, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border.copy(alpha = 0.7f))) {
            Column(Modifier.padding(horizontal = 10.dp, vertical = 6.dp)) {
                Column(Modifier.fillMaxWidth().then(action).heightIn(min = 44.dp), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                    Row(Modifier.heightIn(min = 18.dp).onSizeChanged { headingHeight = it.height }, verticalAlignment = Alignment.CenterVertically) {
                        if (!hidden) {
                            Avatar(reference.author.name, 16.dp, avatarId = reference.author.avatarId, avatarAsset = reference.author.avatarAsset, avatarUrl = reference.author.avatarUrl)
                            Spacer(Modifier.width(6.dp))
                        }
                        Text(if (hidden) "Blocked message" else reference.author.name, Modifier.weight(1f), color = TextMuted, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (onOpen != null && !reference.deleted) { Spacer(Modifier.width(8.dp)); Text("View original", color = TextMuted, fontSize = 11.sp) }
                    }
                    if (!hidden) Text(quoted, color = TextMuted, fontSize = 12.sp, lineHeight = 18.sp, fontStyle = if (reference.deleted) FontStyle.Italic else null,
                        maxLines = if (expanded) Int.MAX_VALUE else 3, overflow = TextOverflow.Ellipsis,
                        onTextLayout = { if (!expanded) clipped = it.hasVisualOverflow })
                }
                ReplyMediaShelf(reference, hidden)
                if (canExpand) {
                    TextButton({ expanded = !expanded }, Modifier.heightIn(min = 48.dp),
                        contentPadding = PaddingValues(0.dp), colors = neutralTextButtonColors()) {
                        Text(if (expanded) "Show less" else "Show more", color = LinkBlue, fontSize = 11.sp, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline)
                    }
                }
            }
        }
    }
}

private val ReplySocketCupPath by lazy {
    Path().apply {
        moveTo(-12f, -2.4f); quadraticTo(-13f, 0f, -12f, 2.4f)
        lineTo(-1f, 4.5f); lineTo(-1f, -4.5f); close()
    }
}
private val ReplySocketCupBrush = Brush.verticalGradient(
    0f to Color(0xFF646B70), 0.32f to Color(0xFFA2A9AD), 0.55f to Color(0xFF70787D), 1f to Color(0xFF30363A),
    startY = -4.5f, endY = 4.5f,
)
private val ReplySocketBorderStroke = Stroke(0.6f)
private val ReplySocketRingStroke = Stroke(0.8f)
private val ReplySocketSheenColor = Color(0xFFC3C8CB).copy(alpha = 0.35f)
private val ReplySocketSheenStart = Offset(-11f, -1.6f)
private val ReplySocketSheenEnd = Offset(-3f, -3f)
private val ReplySocketOuterColor = Color(0xFF252A2D)
private val ReplySocketOuterOffset = Offset(-2.6f, -4.5f)
private val ReplySocketOuterSize = Size(3.2f, 9f)
private val ReplySocketInnerColor = Color(0xFF151719)
private val ReplySocketInnerOffset = Offset(-1.7f, -3.4f)
private val ReplySocketInnerSize = Size(1.4f, 6.8f)

private fun DrawScope.replySocket(position: Offset, angle: Float) {
    withTransform({ translate(position.x, position.y); rotate(angle, Offset.Zero); scale(this@replySocket.density, this@replySocket.density, Offset.Zero) }) {
        drawPath(ReplySocketCupPath, ReplySocketCupBrush)
        drawPath(ReplySocketCupPath, Border, style = ReplySocketBorderStroke)
        drawLine(ReplySocketSheenColor, ReplySocketSheenStart, ReplySocketSheenEnd, strokeWidth = 0.6f)
        drawOval(ReplySocketOuterColor, ReplySocketOuterOffset, ReplySocketOuterSize)
        drawOval(Terracotta, ReplySocketOuterOffset, ReplySocketOuterSize, style = ReplySocketRingStroke)
        drawOval(ReplySocketInnerColor, ReplySocketInnerOffset, ReplySocketInnerSize)
    }
}

/**
 * The backdrop of a composer floating over the end of its conversation (web's .chat-composer::before): solid
 * conversation colour from [sink] below its top edge, about the field's midline, easing out over the 32dp above
 * that, so the conversation (and a pressed row) shows on beside the field's upper half and the field floats over
 * it rather than on a slab. A gradient alone, as on every client: no blur, which smears what scrolls behind into a glow.
 * While someone types, [TypingLine] lays solid colour over the part of the fade behind its row. Its own bounds take
 * touches, so a tap beside the field doesn't reach a message hidden underneath; the fade above draws only.
 */
private fun Modifier.composerBackdrop(sink: Dp) = pointerInput(Unit) {}.drawBehind {
    if (size.height == 0f) return@drawBehind
    val fade = 32.dp.toPx()
    val solid = minOf(sink.toPx(), size.height)
    drawRect(SurfaceConversation, topLeft = Offset(0f, solid), size = Size(size.width, size.height - solid))
    drawRect(Brush.verticalGradient(*arrayOf(0f to SurfaceConversation.copy(alpha = 0f), 9f / 32 to SurfaceConversation.copy(alpha = 0.30f),
        17f / 32 to SurfaceConversation.copy(alpha = 0.62f), 24f / 32 to SurfaceConversation.copy(alpha = 0.86f), 1f to SurfaceConversation),
        startY = solid - fade, endY = solid), topLeft = Offset(0f, solid - fade), size = Size(size.width, fade))
}

@Composable private fun ReplyDraft(reference: MessageReply, state: AppUiState, onCancel: () -> Unit) {
    val hidden = reference.author.id in state.blockedIds && reference.author.id != (state.chatAuthorId ?: state.account?.id)
    val isJoin = !hidden && reference.isJoin
    val innerShape = RoundedCornerShape(12.dp)
    // Recessed concentric quote card (12dp radius inside 20dp composer shell, 8dp inset; no side stripe).
    Box(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }
            .clip(ComposerShape).background(SurfaceComposer).border(1.dp, Border, ComposerShape).padding(8.dp),
    ) {
        Column(
            Modifier.fillMaxWidth().clip(innerShape).background(SurfaceConversation).border(1.dp, Border, innerShape)
                .padding(start = 10.dp, end = 4.dp, top = if (isJoin) 5.dp else 7.dp, bottom = if (isJoin) 5.dp else 8.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(painterResource(R.drawable.lucide_reply_bold), null, Modifier.size(14.dp), tint = TerracottaBright)
                if (!hidden) {
                    Avatar(reference.author.name, 16.dp, avatarId = reference.author.avatarId, avatarAsset = reference.author.avatarAsset, avatarUrl = reference.author.avatarUrl)
                }
                if (isJoin) {
                    val tail = reference.text.ifEmpty { "joined the space." }
                    Text(
                        buildAnnotatedString {
                            withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) { append(reference.author.name) }
                            append(" ")
                            append(tail)
                        },
                        Modifier.weight(1f), color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                } else {
                    Text(
                        buildAnnotatedString {
                            append("Replying to ")
                            withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) {
                                append(if (hidden) "blocked message" else reference.author.name)
                            }
                        },
                        Modifier.weight(1f), color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                val interactions = remember { MutableInteractionSource() }
                IconButton(onCancel, Modifier.size(36.dp), interactionSource = interactions) {
                    Icon(painterResource(R.drawable.lucide_x), "Cancel reply", Modifier.size(16.dp).iconMotion(IconMotion.Close, interactions), tint = TextMuted)
                }
            }
            if (!hidden && !isJoin) {
                val excerpt = reference.fullText ?: reference.text
                val shown = remember(excerpt, reference.mentions, reference.attachments, reference.hasAttachments) {
                    if (excerpt.isEmpty()) quotedText(VoiceMessages.excerptLabel(reference.attachments, reference.hasAttachments), emptyList()) else quotedText(excerpt, reference.mentions)
                }
                Text(shown, color = TextMuted, fontSize = 12.sp, lineHeight = 18.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            ReplyMediaShelf(reference, hidden)
        }
    }
}

/** What a screen reader hears for a newly arrived message, as on web: its author and text, or what it carries. */
internal fun messageAnnouncement(message: ChatMessage): String {
    val attached = message.content.attachments
    val body = message.content.text.ifEmpty {
        when {
            attached.isNotEmpty() && attached.all { it.isVoiceMessage } -> "sent a voice message"
            attached.size == 1 -> "sent a file"
            attached.isNotEmpty() -> "sent ${attached.size} files"
            message.content.gif != null -> "sent a GIF"
            else -> "sent a message"
        }
    }
    return "${message.author.name}: $body"
}

internal const val DELETED_MESSAGE = "This message was deleted."
internal const val DELETED_REPLY = "Original message was deleted."

/** A delivered message: its files on fresh URLs with their live processing state, and its resolved mentions. */
@Composable private fun MessageRow(
    message: ChatMessage, state: MessageRowState, onAttachmentFailed: (ChatAttachment, Int?) -> Unit = { _, _ -> },
    openMention: ((MessageMention) -> Unit)? = null, mentionLabel: (MessageMention) -> String = { "@${it.username}" },
    openAuthor: ((ChatAuthor) -> Unit)? = null,
    grouped: Boolean = false, openHistory: () -> Unit = {},
) {
    // Rows re-run whenever [MessageRowState] changes (any attachment's processing tick, a reaction or pin save).
    // Keep what this message's body takes the same instances unless they changed for it, so its body skips.
    val files = message.content.attachments
    val hasProcessing = remember(files) { files.any { it.state == AttachmentState.PROCESSING } }
    val attachments = remember(files, state.freshAttachmentUrls) {
        if (files.isEmpty() || files.none { it.id in state.freshAttachmentUrls }) files
        else files.map { it.withFreshUrls(state.freshAttachmentUrls[it.id]) }
    }
    val mentions = remember(message.content.text, message.content.mentions) { highlightedMentions(message.content.text, message.content.mentions) }
    MessageRow(
        message.author.name, message.author.isGuest, message.createdAt, message.content.text, false, message.author.avatarId,
        attachments, onAttachmentFailed,
        if (hasProcessing) state.attachmentProgress else emptyMap(),
        if (files.isEmpty() || files.none { it.id in state.localAttachmentPreviews }) emptyMap() else state.localAttachmentPreviews,
        edited = message.forward == null && message.revision > 1 && message.deletedAt == null, openHistory = openHistory,
        mentions = mentions, entries = message.content.mentions,
        openMention = openMention, mentionLabel = mentionLabel, grouped = grouped,
        openAuthor = if (message.author.isGuest || openAuthor == null) null else ({ openAuthor(message.author) }),
        admin = message.author.admin,
        avatarAsset = message.author.avatarAsset, avatarUrl = message.author.avatarUrl,
        deleted = message.deletedAt != null,
        embeds = message.content.embeds,
        gif = message.content.gif,
    )
}
@Composable private fun MessageRow(
    author: String, guest: Boolean, createdAt: String, text: String, pending: Boolean, avatarId: Int? = null,
    attachments: List<ChatAttachment> = emptyList(), onAttachmentFailed: (ChatAttachment, Int?) -> Unit = { _, _ -> },
    attachmentProgress: Map<String, Int> = emptyMap(), localAttachmentPreviews: Map<String, String> = emptyMap(),
    edited: Boolean = false, openHistory: () -> Unit = {}, mentions: List<MentionSpan> = emptyList(), entries: List<MessageMention> = emptyList(),
    openMention: ((MessageMention) -> Unit)? = null, mentionLabel: (MessageMention) -> String = { "@${it.username}" },
    /** No avatar or header under the same person's previous message; the time shows on pointer hover. */
    grouped: Boolean = false,
    openAuthor: (() -> Unit)? = null,
    /** A feedback team member's message (`author.admin`): an ADMIN badge after the name. */
    admin: Boolean = false,
    /** The author's custom picture, over their [avatarId] mascot. */
    avatarAsset: String? = null, avatarUrl: String? = null,
    /** The author deleted it: a muted note in place of its text and files. */
    deleted: Boolean = false,
    /** Link preview cards, under the files (`EmbedViews.kt`). */
    embeds: List<ChatEmbed> = emptyList(),
    /** A KLIPY GIF or sticker, under the text. */
    gif: KlipyGif? = null,
) {
    val hover = remember { MutableInteractionSource() }
    val hovered by hover.collectIsHoveredAsState()
    val context = LocalContext.current
    // The chosen time format (Automatic follows the system's 24-hour setting).
    val hour24 = rememberHour24()
    val formattedTime = remember(createdAt, hour24) { timeLabel(createdAt, hour24) }
    // TalkBack keeps reading the name; the click label names the action.
    val profile = if (openAuthor == null) Modifier else Modifier
        .clickable(role = Role.Button, onClickLabel = "Open profile for $author", onClick = openAuthor)
    // A round ripple and a 48dp touch target that spills into the row's padding,
    // so the layout still matches grouped rows. TalkBack uses the name instead.
    val avatarProfile = if (openAuthor == null) Modifier else Modifier
        .size(34.dp).wrapContentSize(unbounded = true).minimumInteractiveComponentSize()
        .clearAndSetSemantics {}.clip(CircleShape)
        .clickable(role = Role.Button, onClickLabel = "Open profile for $author", onClick = openAuthor)
    val verticalPadding = if (grouped) 3.dp else 4.dp
    Row(Modifier.fillMaxWidth().hoverable(hover).padding(start = 18.dp, end = 18.dp, top = verticalPadding, bottom = verticalPadding)) {
        if (grouped) Box(
            // The empty avatar column still names the author and time for screen readers.
            Modifier.width(34.dp).clearAndSetSemantics {
                contentDescription = listOfNotNull(author, ADMIN_BADGE.takeIf { admin }, "Guest".takeIf { guest }, formattedTime.ifEmpty { null }).joinToString(", ")
            },
            contentAlignment = Alignment.TopCenter,
        ) {
            if (hovered) Text(shortTimeLabel(createdAt, hour24), color = TextMuted, fontSize = 10.sp, lineHeight = 21.sp, maxLines = 1, softWrap = false)
        } else Avatar(author, 34.dp, modifier = avatarProfile, avatarId = avatarId, avatarAsset = avatarAsset, avatarUrl = avatarUrl)
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            if (!grouped) Row(verticalAlignment = Alignment.CenterVertically) {
                // A long name gives way first, so the time and tags stay whole.
                Text(author, Modifier.weight(1f, fill = false).then(profile), fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (admin) { Spacer(Modifier.width(7.dp)); AdminBadge() }
                if (guest) { Spacer(Modifier.width(7.dp)); Surface(color = Color.Transparent, border = BorderStroke(1.dp, Border), shape = SmallShape) { Text("GUEST", Modifier.padding(horizontal = 5.dp, vertical = 2.dp), color = TextMuted, fontSize = 8.sp, fontWeight = FontWeight.Bold) } }
                Spacer(Modifier.width(7.dp)); Text(formattedTime, color = TextMuted, fontSize = 10.sp)
                if (edited) { Spacer(Modifier.width(7.dp)); Text("(edited)", Modifier.clickable(onClickLabel = "Open message history", onClick = openHistory), color = TextMuted, fontSize = 10.sp) }
            }
            // A grouped row's "(edited)" follows its text instead.
            val inlineEdited = grouped && edited
            // Pending messages have emphasis but no mention or link actions.
            val links = remember(text, mentions, pending, deleted) {
                if (deleted || pending || text.isEmpty()) emptyList() else messageLinkRanges(text, mentions.map { it.start until it.end })
            }
            // A file-only message has empty text: show just its files.
            if (deleted) Text(DELETED_MESSAGE, color = TextMuted, fontSize = 14.sp, lineHeight = 21.sp, fontStyle = FontStyle.Italic)
            else if (text.isNotEmpty() || inlineEdited) {
                val parsedBlocks = remember(text) { chat.caper.android.data.parseMessageBlocks(text) }
                val hasCodeBlocks = remember(parsedBlocks) { parsedBlocks.any { it is chat.caper.android.data.ParsedMessageBlock.Code } }
                // Spoilers this row has revealed, by index; tapping one shows it until the row leaves.
                var revealed by remember(text) { mutableStateOf(emptySet<Int>()) }
                if (hasCodeBlocks) {
                    val open by rememberUpdatedState(openMention)
                    val history by rememberUpdatedState(openHistory)
                    val uriHandler = LocalUriHandler.current
                    val linked = if (openMention == null) null else entries
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        parsedBlocks.forEachIndexed { idx, block ->
                            when (block) {
                                is chat.caper.android.data.ParsedMessageBlock.Code -> {
                                    CodeBlockCard(block.code, block.languageId)
                                }
                                is chat.caper.android.data.ParsedMessageBlock.Prose -> {
                                    val isLast = idx == parsedBlocks.lastIndex
                                    val chunkMentions = remember(mentions, block.start, block.end) {
                                        mentions
                                            .filter { it.start >= block.start && it.end <= block.end }
                                            .map { it.copy(start = it.start - block.start, end = it.end - block.start) }
                                    }
                                    val chunkLinks = remember(links, block.start, block.end) {
                                        links
                                            .filter { it.start >= block.start && it.end <= block.end }
                                            .map { it.copy(start = it.start - block.start, end = it.end - block.start) }
                                    }
                                    val annotated = remember(block.text, chunkMentions, linked, chunkLinks, inlineEdited && isLast, uriHandler, revealed) {
                                        messageText(
                                            block.text, chunkMentions, linked, chunkLinks,
                                            { user -> open?.invoke(user) }, { openExternalLink(uriHandler, it) },
                                            if (inlineEdited && isLast) ({ history() }) else null,
                                            revealed,
                                        ) { revealed = revealed + it }
                                    }
                                    MessageLinkText(
                                        annotated,
                                        color = if (pending) TextMuted else MessageText, fontSize = 14.sp, lineHeight = 21.sp,
                                    )
                                }
                            }
                        }
                        if (inlineEdited && parsedBlocks.lastOrNull() is chat.caper.android.data.ParsedMessageBlock.Code) {
                            Text(
                                "(edited)",
                                Modifier.clickable(onClickLabel = "Open message history", onClick = openHistory),
                                color = TextMuted, fontSize = 10.sp,
                            )
                        }
                    }
                } else {
                    val formatted = remember(text) { chat.caper.android.data.formattedMessage(text) }
                    val spoilerRanges = remember(formatted) { formatted.ranges(chat.caper.android.data.FormatStyle.SPOILER) }
                    val blocks = remember(formatted) { formatted.runs.any { it.spoiler || it.quote } }
                    if (mentions.isEmpty() && links.isEmpty() && !inlineEdited && !blocks) Text(remember(text, formatted, spoilerRanges) { messageText(text, emptyList(), preformatted = formatted, precomputedSpoilers = spoilerRanges) }, color = if (pending) TextMuted else MessageText, fontSize = 14.sp, lineHeight = 21.sp)
                    else {
                        // Pills and links are link annotations: their tap is consumed before the row's long-press handler sees it.
                        val open by rememberUpdatedState(openMention)
                        val history by rememberUpdatedState(openHistory)
                        val uriHandler = LocalUriHandler.current
                        val linked = if (openMention == null) null else entries
                        val annotated = remember(text, formatted, spoilerRanges, mentions, linked, links, inlineEdited, uriHandler, revealed) {
                            messageText(text, mentions, linked, links, { user -> open?.invoke(user) }, { openExternalLink(uriHandler, it) }, if (inlineEdited) ({ history() }) else null,
                                revealed, preformatted = formatted, precomputedSpoilers = spoilerRanges) { revealed = revealed + it }
                        }
                        // Nothing inside a hidden spoiler can be opened, from the text or from TalkBack.
                        val people = remember(formatted, spoilerRanges, mentions, linked, revealed) {
                            linked?.let { mentions.filterNot { inHiddenSpoiler(formatted, spoilerRanges, revealed, it.start, it.end) }.mapNotNull { span -> mentionedUser(span, it) }.distinct() }.orEmpty()
                        }
                        val shownLinks = remember(formatted, spoilerRanges, links, revealed) {
                            links.filterNot { inHiddenSpoiler(formatted, spoilerRanges, revealed, it.start, it.end) }
                        }
                        val actions = remember(people, shownLinks, inlineEdited, text, uriHandler, mentionLabel) {
                            people.map { user -> CustomAccessibilityAction("Open profile for ${mentionLabel(user)}") { open?.invoke(user); true } } +
                                shownLinks.map { link -> CustomAccessibilityAction("Open link ${text.substring(link.start, link.end)}") { openExternalLink(uriHandler, link.href); true } } +
                                listOfNotNull(if (inlineEdited) CustomAccessibilityAction("Open message history") { history(); true } else null)
                        }
                        // TalkBack also reaches each pill, link and the inline "(edited)" through labelled custom actions.
                        MessageLinkText(
                            annotated,
                            color = if (pending) TextMuted else MessageText, fontSize = 14.sp, lineHeight = 21.sp,
                            actions = actions,
                        )
                    }
                }
            }
            if (!deleted) gif?.let { MessageGif(it) }
            if (!deleted && attachments.isNotEmpty()) {
                val caption = remember(author, formattedTime) {
                    when {
                        author.isEmpty() -> formattedTime
                        formattedTime.isEmpty() -> author
                        else -> "$author · $formattedTime"
                    }
                }
                MessageAttachments(
                    attachments, pending, onAttachmentFailed, attachmentProgress, localAttachmentPreviews,
                    caption = caption,
                )
            }
            if (!deleted) MessageEmbeds(embeds)
            if (!deleted && !pending) {
                val cardLinks = remember(links) { links.mapNotNull { chat.caper.android.data.messageLink(it.href) }.distinctBy { it.second }.take(5) }
                if (cardLinks.isNotEmpty()) MessageLinkCards(text, precomputedLinks = cardLinks)
            }
        }
    }
}

/** Static, noninteractive placeholders shared by channel and thread loading. */
@Composable private fun MessageSkeleton(modifier: Modifier = Modifier, rows: Int = 5, label: String = "Loading messages") {
    Column(modifier.fillMaxWidth().clearAndSetSemantics {
        contentDescription = label
        progressBarRangeInfo = ProgressBarRangeInfo.Indeterminate
    }) {
        repeat(rows) { index ->
            Row(Modifier.fillMaxWidth().height(70.dp).padding(horizontal = 18.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.size(34.dp).background(Border, CircleShape))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Box(Modifier.width(96.dp).height(12.dp).background(Border, SmallShape))
                    Box(Modifier.fillMaxWidth(if (index % 2 == 0) 0.76f else 0.54f).height(10.dp).background(Border, SmallShape))
                }
            }
        }
    }
}

/**
 * Why Attach is disabled, or null when it can be used, worded as on every client: checking while upload settings
 * or the conversation load, unavailable once either fails, and the attachment limit.
 */
internal fun attachDisabledReason(state: AppUiState, target: AttachmentDraftTarget? = state.selectedChannel?.id?.let { AttachmentDraftTarget(it) }): String? = when {
    (state.uploadsChecked && !state.uploadsEnabled) || state.messagesError != null || state.sessionError != null -> "File uploads are unavailable"
    target?.threadRootId != null && state.thread?.error != null -> "File uploads are unavailable"
    !state.uploadsEnabled || state.chatAuthorId == null || state.messagesLoading || (target?.threadRootId != null && state.thread?.loading == true) -> "Checking file uploads…"
    state.attachmentDrafts[target].orEmpty().size >= AttachmentPolicy.MAX_ATTACHMENTS -> "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files."
    else -> null
}

/** Dictated words over the field's selection, spaced from the words around them; null when too long. */
internal fun dictateAtSelection(value: TextFieldValue, words: String): TextFieldValue? {
    val text = VoiceMessages.dictationText(value.text.substring(0, value.selection.min), value.text.substring(value.selection.max), words)
    return if (text.isEmpty()) null else insertEmojiAtSelection(value, text)
}

/** Replaces the field's selection (or inserts at the caret), within the 4,000-character limit. */
internal fun insertEmojiAtSelection(value: TextFieldValue, emoji: String): TextFieldValue? =
    insertEmoji(value, EmojiToken(value.selection.min, value.selection.max, ""), emoji)

/** A composer's emoji control: the emoji picker, inserting at the field's selection. */
@Composable internal fun EmojiInsertButton(
    enabled: Boolean, interaction: (Boolean) -> Unit = {},
    load: (suspend (chat.caper.android.data.KlipyKind, String, Int, chat.caper.android.data.KlipyAdRequest?) -> chat.caper.android.data.KlipyPage)? = null,
    mediaAvailable: Boolean = false,
    sendMedia: (chat.caper.android.model.KlipyGif, chat.caper.android.data.KlipyKind, String) -> Boolean = { _, _, _ -> false },
    insert: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    LabelTooltip("Emoji") {
        val interactions = remember { MutableInteractionSource() }
        IconButton({ open = true; interaction(true) }, Modifier.size(48.dp).semantics { contentDescription = "Emojis, GIFs and stickers" }, enabled = enabled, interactionSource = interactions) {
            Icon(painterResource(R.drawable.lucide_smile), null, Modifier.size(20.dp).iconMotion(IconMotion.Emoji, interactions), tint = if (enabled) TextMuted else TextMuted.copy(alpha = 0.4f))
        }
    }
    if (open) ComposerMediaPicker(load, mediaAvailable, { open = false; interaction(false) }, { gif, kind, query -> enabled && sendMedia(gif, kind, query) }) { emoji ->
        open = false; interaction(false)
        if (enabled) insert(emoji)
    }
}

/**
 * The composer's attach control. With a [drawer] it opens the attach drawer (photo library, camera,
 * Files and Send), which stays openable at the attachment limit to explain it; otherwise a menu of
 * the system photo picker, the document picker and Paste.
 */
@Composable internal fun AttachButton(
    disabledReason: String?, add: (List<android.net.Uri>) -> Unit, interaction: (Boolean) -> Unit = {},
    /** Imports files copied to the clipboard, where a composer supports it. */
    paste: (() -> Unit)? = null,
    /** Conversation launchers live outside transient thread panels and retain their original target. */
    pick: ((Boolean) -> Unit)? = null,
    drawer: AttachDrawerHost? = null,
    /** Docks the drawer below the composer instead of a sheet over it. */
    dock: AttachDock? = null,
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val limitReason = "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files."
    val enabled = disabledReason == null || (drawer != null && disabledReason == limitReason)
    var open by remember { mutableStateOf(false) }
    var picking by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(picking) { interaction(open || picking) }
    val media = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(AttachmentPolicy.MAX_ATTACHMENTS)) {
        add(it); picking = false; interaction(open)
    }
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) {
        add(it); picking = false; interaction(open)
    }
    // The camera writes into a private file; saved so a capture survives the activity being recreated.
    val context = LocalContext.current
    var capture by rememberSaveable { mutableStateOf<String?>(null) }
    val captured: (Boolean) -> Unit = { ok ->
        capture?.let { if (ok) add(listOf(android.net.Uri.parse(it))) }
        capture = null; picking = false; interaction(open)
    }
    val takePhoto = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture(), captured)
    val recordVideo = rememberLauncherForActivityResult(ActivityResultContracts.CaptureVideo(), captured)
    fun launch(photos: Boolean) {
        if (pick != null) { pick(photos); return }
        picking = true
        runCatching {
            if (photos) media.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            else documents.launch(arrayOf("*/*"))
        }.onFailure { picking = false; interaction(open) }
    }
    if (drawer != null) {
        // Prepare the gallery from the press (or keyboard focus) that opens the drawer, so it opens
        // filled without every composer holding the newest thumbnails. TalkBack opens it without a
        // press, so with touch exploration on the composer still prepares it up front.
        val scope = rememberCoroutineScope()
        val attachInteractions = remember { MutableInteractionSource() }
        LaunchedEffect(attachInteractions) {
            if (context.getSystemService(android.view.accessibility.AccessibilityManager::class.java)?.isTouchExplorationEnabled == true) {
                scope.launch { AttachDrawerCache.warm(context) }
            }
            attachInteractions.interactions.collect {
                if (it is PressInteraction.Press || it is FocusInteraction.Focus) scope.launch { AttachDrawerCache.warm(context) }
            }
        }
        val docked = dock?.open == true
        LabelTooltip(if (docked) "Close attachments" else "Attach") { IconButton({
            when {
                dock == null -> { open = true; interaction(true) }
                // The ✕ goes back to typing.
                dock.open -> { dock.open = false; keyboard?.show() }
                else -> { keyboard?.hide(); dock.open = true }
            }
        }, Modifier.size(48.dp).semantics {
            contentDescription = if (docked) "Close attachments" else "Attach files"
            (disabledReason?.takeIf { it != limitReason } ?: AttachCapacity.hint(drawer.files.size))?.let { stateDescription = it }
        }, enabled = enabled, interactionSource = attachInteractions) {
            Icon(painterResource(if (docked) R.drawable.lucide_x else R.drawable.lucide_plus), null,
                Modifier.size(20.dp).iconMotion(if (docked) IconMotion.Close else IconMotion.Plus, attachInteractions),
                tint = if (!enabled) TextMuted.copy(alpha = 0.4f) else if (open || docked) Text else TextMuted)
        } }
        val camera: (Boolean) -> Unit = { video ->
            val uri = cameraCaptureUri(context, video)
            if (uri != null) {
                capture = uri.toString(); picking = true
                runCatching { if (video) recordVideo.launch(uri) else takePhoto.launch(uri) }
                    .onFailure { capture = null; picking = false }
            }
        }
        // Docked, pickers and the camera leave the drawer open behind them, as on iPhone.
        if (dock != null) SideEffect {
            dock.content = AttachDockContent(drawer, add, gallery = { launch(true) }, files = { launch(false) }, camera = camera)
            if (!enabled) dock.open = false
        }
        else if (open && enabled) AttachDrawer(
            drawer, add,
            gallery = { open = false; launch(true) },
            files = { open = false; launch(false) },
            camera = camera,
            onDismiss = { open = false; interaction(picking) },
        )
        return
    }
    Box {
        LabelTooltip("Attach") {
            val interactions = remember { MutableInteractionSource() }
            IconButton({ open = true; interaction(true) }, Modifier.size(48.dp).semantics {
                contentDescription = "Attach files"
                if (disabledReason != null) stateDescription = disabledReason
            }, enabled = enabled, interactionSource = interactions) {
                Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(20.dp).iconMotion(IconMotion.Plus, interactions), tint = if (enabled) TextMuted else TextMuted.copy(alpha = 0.4f))
            }
        }
        DropdownMenu(open, { open = false; interaction(picking) }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
            DropdownMenuItem(text = { Text("Photos and videos", fontSize = 13.sp) }, leadingIcon = { MenuItemIcon(R.drawable.lucide_image) }, onClick = {
                if (pick != null) { open = false; pick(true); return@DropdownMenuItem }
                open = false; picking = true
                runCatching { media.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) }
                    .onFailure { picking = false; interaction(false) }
            })
            DropdownMenuItem(text = { Text("Files", fontSize = 13.sp) }, leadingIcon = { MenuItemIcon(R.drawable.lucide_file) }, onClick = {
                if (pick != null) { open = false; pick(false); return@DropdownMenuItem }
                open = false; picking = true
                runCatching { documents.launch(arrayOf("*/*")) }
                    .onFailure { picking = false; interaction(false) }
            })
            paste?.let { paste ->
                DropdownMenuItem(text = { Text("Paste from clipboard", fontSize = 13.sp) }, leadingIcon = { MenuItemIcon(R.drawable.lucide_clipboard_paste) }, onClick = {
                    open = false; interaction(false)
                    paste()
                })
            }
        }
    }
}

/**
 * Message text: resolved mentions as pills (text #F3F4F5, one weight step bolder, terracotta at 24%),
 * then [links] (found outside the mentions, `data/Links.kt`) in baby-blue rounded pills.
 * Inline icon placeholders are presentation only; message actions use the original content text.
 * URL backgrounds, quote bars and spoiler backgrounds are drawn by [MessageLinkText]; mention backgrounds remain span styles.
 * Spoilers stay hidden, with their links and mentions inert, until tapped ([reveal] with the spoiler's index);
 * [revealed] lists the ones this view shows.
 * [openHistory] appends a grouped row's "(edited)" marker right after the text.
 * [quiet] marks quoted text (a forwarded original): every mention gets the [QuietMentionPill], with no link.
 */
internal fun messageText(
    text: String, mentions: List<MentionSpan>, entries: List<MessageMention>? = null, links: List<LinkRange> = emptyList(),
    open: (MessageMention) -> Unit = {}, openLink: (String) -> Unit = {}, openHistory: (() -> Unit)? = null,
    revealed: Set<Int> = emptySet(), quiet: Boolean = false,
    preformatted: chat.caper.android.data.FormattedMessage? = null,
    precomputedSpoilers: List<IntRange>? = null,
    reveal: (Int) -> Unit = {},
) = buildAnnotatedString {
    val formatted = preformatted ?: chat.caper.android.data.formattedMessage(text)
    val spoilers = precomputedSpoilers ?: formatted.ranges(chat.caper.android.data.FormatStyle.SPOILER)
    val quotes = formatted.ranges(chat.caper.android.data.FormatStyle.QUOTE)
    val rendered = quoteBreaks(formatted.text, quotes)
    val shownLinks = links.filterNot { inHiddenSpoiler(formatted, spoilers, revealed, it.start, it.end) }
    val renderedLinks = shownLinks.map { it.copy(start = formatted.displayed(it.start), end = formatted.displayed(it.end)) }
    var cursor = 0
    renderedLinks.forEach { link ->
        append(rendered.substring(cursor, link.start))
        appendInlineContent(ChainLinkInline)
        append(rendered.substring(link.start, link.end))
        cursor = link.end
    }
    append(rendered.substring(cursor))
    // Boundaries sit before an icon at that offset: a URL owns its leading icon,
    // while the preceding formatting run/mention never absorbs it.
    fun renderedOffset(offset: Int) = offset + renderedLinks.count { it.start < offset }
    fun displayed(offset: Int) = renderedOffset(formatted.displayed(offset))
    mentions.forEach { span ->
        if (inHiddenSpoiler(formatted, spoilers, revealed, span.start, span.end)) return@forEach
        // With [entries], a person's pill is a link (focusable, Enter-activatable; 32% while hovered, focused or pressed).
        val user = entries?.takeIf { !quiet }?.let { mentionedUser(span, it) }
        if (quiet) addStyle(QuietMentionPill, displayed(span.start), displayed(span.end))
        else if (user == null) addStyle(MentionPill, displayed(span.start), displayed(span.end))
        else addLink(LinkAnnotation.Clickable("mention:${span.name}", MentionPillLink) { open(user) }, displayed(span.start), displayed(span.end))
    }
    // Only http(s) URLs reach here, and they open outside the app.
    shownLinks.forEach { link -> addLink(LinkAnnotation.Url(link.href, MessageLink) { openLink(link.href) }, displayed(link.start), displayed(link.end)) }
    var runOffset = 0
    formatted.runs.forEach { run ->
        run.spanStyle()?.let { addStyle(it, renderedOffset(runOffset), renderedOffset(runOffset + run.text.length)) }
        runOffset += run.text.length
    }
    spoilers.forEachIndexed { index, range ->
        val start = renderedOffset(range.first)
        val end = renderedOffset(range.last + 1)
        if (index in revealed) addStringAnnotation(SpoilerText, SPOILER_SHOWN, start, end)
        else {
            addStringAnnotation(SpoilerText, SPOILER_HIDDEN, start, end)
            addStyle(SpanStyle(color = Color.Transparent), start, end)
            addLink(LinkAnnotation.Clickable(SpoilerReveal, HiddenSpoiler) { reveal(index) }, start, end)
        }
    }
    if (quotes.isNotEmpty()) {
        val built = toAnnotatedString().text
        quotes.forEach { addQuoteBlock(built, renderedOffset(it.first), renderedOffset(it.last + 1)) }
    }
    openHistory?.let { history ->
        append(" ")
        withLink(LinkAnnotation.Clickable("edited", EditedMarker) { history() }) { append("(edited)") }
    }
}

/** Whether source range [start]..[end] of [formatted] touches a spoiler in [spoilers] not in [revealed]. */
internal fun inHiddenSpoiler(
    formatted: chat.caper.android.data.FormattedMessage,
    spoilers: List<IntRange>,
    revealed: Set<Int>,
    start: Int,
    end: Int,
): Boolean {
    if (spoilers.isEmpty()) return false
    val from = formatted.displayed(start)
    val to = formatted.displayed(end)
    return spoilers.withIndex().any { (index, range) -> index !in revealed && from <= range.last && to > range.first }
}

/** Whether source range [start]..[end] of message [text] touches a spoiler (by index) not in [revealed]. */
internal fun inHiddenSpoiler(text: String, revealed: Set<Int>, start: Int, end: Int): Boolean {
    val formatted = chat.caper.android.data.formattedMessage(text)
    return inHiddenSpoiler(formatted, formatted.ranges(chat.caper.android.data.FormatStyle.SPOILER), revealed, start, end)
}

private val HiddenSpoiler = TextLinkStyles(SpanStyle(color = Color.Transparent), focusedStyle = SpanStyle(color = Color.Transparent, background = TerracottaWash))
private val MentionPill = SpanStyle(color = Text, fontWeight = FontWeight.Medium, background = Terracotta.copy(alpha = 0.24f))
private val MentionPillActive = SpanStyle(background = Terracotta.copy(alpha = 0.32f))
private val MentionPillLink = TextLinkStyles(MentionPill, focusedStyle = MentionPillActive, hoveredStyle = MentionPillActive, pressedStyle = MentionPillActive)
/** Quoted text (reply quotes, the reply draft, forwarded originals): two-thirds of the body pill's tint, the excerpt's own weight. */
private val QuietMentionPill = SpanStyle(color = Text, background = Terracotta.copy(alpha = 0.16f))

/** A plain quoted excerpt with the quoted message's resolved [mentions] quietly highlighted (source offsets, no formatting). */
internal fun quotedText(text: String, mentions: List<MessageMention>) = buildAnnotatedString {
    append(text)
    highlightedMentions(text, mentions).forEach { addStyle(QuietMentionPill, it.start, it.end) }
}
internal const val ChainLinkInline = "chain-link"
private val MessageInlineContent: Map<String, InlineTextContent> = mapOf(ChainLinkInline to InlineTextContent(
    Placeholder(16.sp, 12.sp, PlaceholderVerticalAlign.TextCenter),
) {
    Icon(painterResource(R.drawable.lucide_link), null, Modifier.fillMaxSize().padding(end = 4.dp), tint = LinkBlue)
})
internal fun messageInlineContent(): Map<String, InlineTextContent> = MessageInlineContent
private val MessageLinkActive = SpanStyle(color = LinkBlueActive, textDecoration = TextDecoration.Underline)
internal val MessageLink = TextLinkStyles(
    SpanStyle(color = LinkBlue),
    focusedStyle = MessageLinkActive, hoveredStyle = MessageLinkActive, pressedStyle = MessageLinkActive,
)
private val EditedMarker = TextLinkStyles(SpanStyle(color = TextMuted, fontSize = 10.sp))

/** Opens an http(s) link in the system browser (or the app that handles it); with neither, the tap does nothing. */
internal fun openExternalLink(uriHandler: UriHandler, href: String) {
    runCatching { uriHandler.openUri(href) }
}

/**
 * Who is typing, on a 16dp row above the field that keeps its height when nobody is. While someone types, the row
 * sits on solid conversation colour that eases in over the 12dp above it (web's `.chat-typing::before`), [bleed]
 * past each side to the composer's full width, so messages scrolled up under it pass behind the label instead of
 * through it. It fades in briefly and goes at once, and stops short of the newest message, which the list keeps 16dp
 * above the composer. Drawn behind the label and only over the row and the fade above it, never the field below.
 */
@Composable private fun TypingIndicatorSlot(viewModel: CaperViewModel, bleed: Dp) {
    val authors by viewModel.typingAuthors.collectAsStateWithLifecycle()
    TypingLine(authors, bleed = bleed)
}

@Composable private fun TypingLine(authors: List<ChatAuthor>, bleed: Dp) {
    // One typist's status (their word, and their emoji in place of the dots); two or more read plainly.
    val indicator = typingIndicator(authors)
    val label = indicator.label
    var shown by remember { mutableStateOf(TypingIndicator("", emptyList())) }
    LaunchedEffect(indicator) { if (label.isNotEmpty()) shown = indicator else { kotlinx.coroutines.delay(180); shown = TypingIndicator("", emptyList()) } }
    val alpha by androidx.compose.animation.core.animateFloatAsState(if (label.isNotEmpty()) 1f else 0f, androidx.compose.animation.core.tween(180), label = "typing")
    val typing = label.isNotEmpty()
    val still = reducedMotion()
    val ground = remember { Animatable(0f) }
    LaunchedEffect(typing, still) {
        if (typing && !still) ground.animateTo(1f, tween(MOTION_FAST, easing = EaseOut)) else ground.snapTo(if (typing) 1f else 0f)
    }
    // Web's role="status": screen readers hear who starts typing.
    // The backdrop draws outside the label's alpha layer, so that layer neither fades nor clips it.
    Row(Modifier.fillMaxWidth().height(16.dp).drawBehind {
        val strength = ground.value
        if (strength == 0f) return@drawBehind
        val side = bleed.toPx()
        val above = 6.dp.toPx()
        val fade = 10.dp.toPx()
        val below = 24.dp.toPx()
        val width = size.width + 2 * side
        val top = -above
        val solidTop = top + fade
        drawRect(Brush.verticalGradient(
            0f to SurfaceConversation.copy(alpha = 0f),
            0.28f to SurfaceConversation.copy(alpha = 0.30f),
            0.53f to SurfaceConversation.copy(alpha = 0.62f),
            0.75f to SurfaceConversation.copy(alpha = 0.86f),
            1f to SurfaceConversation,
            startY = top,
            endY = solidTop,
        ), topLeft = Offset(-side, top), size = Size(width, fade), alpha = strength)
        drawRect(SurfaceConversation, topLeft = Offset(-side, solidTop), size = Size(width, (size.height + below - solidTop).coerceAtLeast(0f)), alpha = strength)
    }.graphicsLayer { this.alpha = alpha }.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        if (shown.label.isNotEmpty()) TypingIndicatorContent(shown)
    }
}

/** The dots, or one typist's emoji in their place, then the label: the typing row and its Settings preview. */
@Composable internal fun TypingIndicatorContent(indicator: TypingIndicator) {
    if (indicator.emojis.isEmpty()) TypingDots() else TypingEmojis(indicator.emojis)
    Text(indicator.label, color = TextMuted, fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** A typist's emoji (up to 3) in the dots' place, bouncing in turn like them, still when animations are off or covered. */
@Composable private fun TypingEmojis(emojis: List<String>) {
    val still = reducedMotion() || LocalSpaceGlowPaused.current
    val transition = if (still) null else androidx.compose.animation.core.rememberInfiniteTransition(label = "typing-emojis")
    // The label says who is typing; the emoji are decoration.
    Row(Modifier.clearAndSetSemantics {}, horizontalArrangement = Arrangement.spacedBy(1.dp), verticalAlignment = Alignment.CenterVertically) {
        emojis.forEachIndexed { index, emoji ->
            val bounceState = transition?.let { typingBounce(it, index) }
            EmojiImage(emoji, null, Modifier.size(12.dp).graphicsLayer {
                translationY = -2.dp.toPx() * (bounceState?.value ?: 0f)
            })
        }
    }
}

/** The bounce of the [index]th dot or emoji: 1.2 s, staggered by .15 s; 0 at rest, 1 at the top. */
@Composable private fun typingBounce(transition: androidx.compose.animation.core.InfiniteTransition, index: Int): State<Float> =
    transition.animateFloat(0f, 0f, androidx.compose.animation.core.infiniteRepeatable(
        androidx.compose.animation.core.keyframes {
            durationMillis = 1_200
            0f at 0 using androidx.compose.animation.core.FastOutSlowInEasing
            1f at 360 using androidx.compose.animation.core.FastOutSlowInEasing
            0f at 720
        },
        initialStartOffset = androidx.compose.animation.core.StartOffset(150 * index),
    ), label = "bounce$index")

/** Web's three 4px dots: 1.2 s bounce staggered by .15 s, still when animations are off or covered. */
@Composable private fun TypingDots() {
    val still = reducedMotion() || LocalSpaceGlowPaused.current
    val transition = if (still) null else androidx.compose.animation.core.rememberInfiniteTransition(label = "typing-dots")
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
        repeat(3) { index ->
            val bounceState = transition?.let { typingBounce(it, index) }
            Box(Modifier.size(4.dp).graphicsLayer {
                val bounce = bounceState?.value ?: 0f
                translationY = -3.dp.toPx() * bounce
                alpha = .45f + .55f * bounce
            }.clip(CircleShape).background(TextMuted))
        }
    }
}

/** Web's `.chat-counter` tones at 3,500, 3,750 and 3,900 characters. */
/** Muted gray at 3,000, warming gradually through gold and orange to red near the limit, as web's counter.ts. */
internal fun counterTone(count: Int): Color {
    // 0 at 3,000, 1 at 3,950; squared, so it stays near gray, then hurries toward red.
    val linear = ((count - 3000) / 950f).coerceIn(0f, 1f)
    val warmth = linear * linear
    val ramp = listOf(0f to TextMuted, 0.35f to PinGold, 0.65f to Color(0xFFEDA361), 1f to Color(0xFFFF827C))
    for ((from, to) in ramp.zipWithNext()) {
        if (warmth < to.first) return lerp(from.second, to.second, (warmth - from.first) / (to.first - from.first))
    }
    return ramp.last().second
}

@Composable private fun mascotVector(index: Int): ImageVector? {
    val context = LocalContext.current
    val cached = remember(index) { AvatarArtwork.cachedVector(index) }
    if (cached != null) return cached
    val loaded by produceState<ImageVector?>(initialValue = null, index) {
        value = null
        value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            AvatarArtwork.vector(context, index)
        }
    }
    return loaded
}

/**
 * A person's avatar: their custom picture ([avatarAsset]/[avatarUrl], see [pictureOf]) aspect-filled
 * in a rounded square ([PictureShape]) over the saved mascot ([avatarId]), which shows (in its
 * circle) while the picture loads, when it fails and when there is none; initials only without a
 * valid mascot. The speaking ring and an [outline] (voice stacks) follow whichever shape shows;
 * presence dots stay outside, at the bottom-right corner. [voiceRing] (your call's faces) draws the speaking
 * ring as a 2dp gap in the surrounding colour and 2dp of voice green, outside the avatar.
 */
@Composable internal fun Avatar(
    name: String, size: Dp, modifier: Modifier = Modifier, avatarId: Int? = null, speaking: Boolean = false,
    avatarAsset: String? = null, avatarUrl: String? = null, outline: BorderStroke? = null, voiceRing: Boolean = false,
) {
    val index = caperAvatarIndex(avatarId)
    val picture = pictureOf(avatarAsset, avatarUrl)
    // The picture is on screen: transparent pixels in it must not reveal the mascot.
    var pictureShown by remember(picture) { mutableStateOf(false) }
    val shape = if (pictureShown) PictureShape else CircleShape
    Box(
        modifier
            // Web: caper-green border with a soft outer ring while speaking.
            .size(size)
            .then(if (speaking) Modifier.drawBehind {
                // Your call's faces: the gap shows the surface behind, then a solid voice-green ring.
                val ring = if (voiceRing) VoiceSessionGreen else CaperGreen.copy(alpha = .2f)
                val stroke = (if (voiceRing) 2.dp else 3.dp).toPx()
                val gap = if (voiceRing) 2.dp.toPx() + stroke / 2 else 1.5.dp.toPx()
                if (pictureShown) {
                    val outer = Size(this.size.width + gap * 2, this.size.height + gap * 2)
                    drawRoundRect(ring, topLeft = Offset(-gap, -gap), size = outer,
                        cornerRadius = androidx.compose.ui.geometry.CornerRadius(outer.minDimension * .3f), style = Stroke(stroke))
                } else drawCircle(ring, radius = this.size.minDimension / 2 + gap, style = Stroke(stroke))
            } else Modifier)
            .then(if (outline != null) Modifier.border(outline, shape) else Modifier)
            .clip(shape)
            // Bundled image avatars retain their transparent backing. Initials
            // still need contrast against every surface.
            .then(if (index == null) Modifier.background(if (size > 32.dp) SurfaceRaised else SurfaceComposer) else Modifier)
            .then(if (speaking && !voiceRing) Modifier.border(2.dp, CaperGreen, shape) else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        if (!pictureShown) {
            if (index == null) Text(initialOf(name), fontWeight = FontWeight.Black, fontSize = (size.value * .38f).sp)
            else mascotVector(index)?.let {
                Image(painter = rememberVectorPainter(it), contentDescription = null, modifier = Modifier.fillMaxSize())
            }
        }
        if (picture != null) PictureImage(picture, size, Modifier.fillMaxSize()) { pictureShown = it }
    }
}

/**
 * A group DM's picture (web's GroupAvatar): two of its other members, overlapping, the front one cut from the one behind by
 * a [ring] of the surface it sits on; one member fills it. Decorative, like [Avatar].
 */
@Composable internal fun GroupAvatar(group: DirectGroup, accountId: String?, size: Dp, modifier: Modifier = Modifier, ring: Color = SurfaceSidebar) {
    val others = group.others(accountId).ifEmpty { group.members }
    val front = others.firstOrNull()
    val back = others.getOrNull(1)
    Box(modifier.size(size).clearAndSetSemantics {}) {
        if (front == null) Avatar(group.title, size)
        else if (back == null) Avatar(front.displayName, size, avatarId = front.avatarId, avatarAsset = front.avatarAsset, avatarUrl = front.avatarUrl)
        else {
            val small = size * .72f
            Avatar(back.displayName, small, Modifier.align(Alignment.TopStart), avatarId = back.avatarId, avatarAsset = back.avatarAsset, avatarUrl = back.avatarUrl)
            Avatar(front.displayName, small, Modifier.align(Alignment.BottomEnd), avatarId = front.avatarId, avatarAsset = front.avatarAsset, avatarUrl = front.avatarUrl,
                outline = BorderStroke(1.5.dp, ring))
        }
    }
}

/**
 * Sign-in, onboarding and first-space pages. The wordmark's dot opens the Caper Clicker, which works signed
 * out (local save only); pages that pass no [onReportSquishes] leave its squishes unreported.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable private fun AuthFrame(onReportSquishes: (Int, Int) -> Unit = { _, _ -> }, content: @Composable ColumnScope.() -> Unit) {
    // The keyboard shrinks this frame (the root pads for it), and sign-in keeps the field focused
    // after a failed request. Scroll rather than clip, and keep the end of the form (its error and
    // primary button) above the keyboard; otherwise the button sits hidden behind it.
    val scroll = rememberScrollState()
    val keyboard = WindowInsets.isImeVisible
    LaunchedEffect(keyboard, scroll.maxValue) { if (keyboard) scroll.scrollTo(scroll.maxValue) }
    var clicker by remember { mutableStateOf(false) }
    // Outside SelectionContainer, so the game's text isn't selectable.
    if (clicker) CaperClickerDialog(onReportSquishes = onReportSquishes, onDismiss = { clicker = false })
    SelectionContainer {
        BoxWithConstraints(Modifier.fillMaxSize().background(Blackout).verticalScroll(scroll)) {
            val narrow = maxWidth <= 480.dp
            Column(
                Modifier.padding(horizontal = if (narrow) 20.dp else 0.dp).widthIn(max = 440.dp).fillMaxWidth()
                    .align(Alignment.TopCenter).padding(vertical = if (narrow) 32.dp else 64.dp),
            ) {
                Wordmark(openClicker = { clicker = true })
                Spacer(Modifier.height(if (narrow) 42.dp else 56.dp))
                content()
            }
        }
    }
}

/**
 * Web's one primary button for sign-in and the profile (account/controls.tsx): compact, with a
 * spinner beside the pending label and a minimum width so that label never resizes it. Disabled
 * or pending, it steps back to neutral chrome, as on web.
 */
@Composable private fun PrimaryButton(
    label: String, pendingLabel: String, pending: Boolean, enabled: Boolean, modifier: Modifier = Modifier,
    minWidth: Dp = 200.dp, contentPadding: PaddingValues = PaddingValues(horizontal = 20.dp, vertical = 16.dp), onClick: () -> Unit,
) = Button(
    onClick, modifier.widthIn(min = minWidth), enabled = enabled && !pending, shape = MaterialTheme.shapes.small,
    colors = primaryButtonColors(),
    contentPadding = contentPadding,
) {
    if (pending) {
        CircularProgressIndicator(Modifier.size(16.dp), color = LocalContentColor.current, strokeWidth = 2.dp)
        Spacer(Modifier.width(12.dp))
        Text(pendingLabel)
    } else {
        Text(label)
        Spacer(Modifier.width(12.dp))
        Icon(painterResource(R.drawable.lucide_arrow_right), null, Modifier.size(20.dp))
    }
}

/** Web's status pages for a launch that didn't load: today's character, what failed and Try again. */
@Composable private fun UnavailableScreen(screen: SessionScreen.Unavailable, loggingOut: Boolean, error: String?, retry: () -> Unit, logout: () -> Unit) = AuthFrame {
    Avatar("Caper", 72.dp, Modifier.padding(bottom = 20.dp), avatarId = LocalBrandAvatar.current)
    Text(if (screen.account == null) "Caper didn’t load." else "Spaces are unavailable.", Modifier.semantics { heading() },
        style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
    Text(if (screen.account == null) "Check your connection, then try again." else screen.message,
        Modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, lineHeight = 24.sp)
    // A failed Log out says so here.
    error?.let { Text(it, Modifier.padding(top = 12.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
    PrimaryButton("Try again", "Loading…", false, !loggingOut, Modifier.align(Alignment.End).padding(top = 24.dp), onClick = retry)
    // Like the Apple clients: a session that keeps failing can still sign out.
    TextButton(logout, Modifier.align(Alignment.End).padding(top = 4.dp), enabled = !loggingOut, shape = MaterialTheme.shapes.small,
        colors = neutralTextButtonColors(TextMuted)) { Text(if (loggingOut) "Logging out…" else "Log out") }
}

/**
 * Web's sign-in error box (login.tsx). It stays in place, dimmed, while it is outdated (the field
 * was edited) or a request is running, until the next result replaces it, so the form never jumps.
 */
@Composable private fun SignInError(error: String, dimmed: Boolean, textPadding: PaddingValues) {
    val alpha by animateFloatAsState(if (dimmed) 0.55f else 1f, if (reducedMotion()) snap() else tween(150), label = "sign-in error")
    // Announced at once, like web's role="alert".
    Surface(Modifier.fillMaxWidth().padding(top = 20.dp).alpha(alpha).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Assertive },
        color = Color.Transparent, border = BorderStroke(1.dp, Danger), shape = MaterialTheme.shapes.small) {
        Text(error, Modifier.padding(textPadding), lineHeight = 24.sp)
    }
}

@Composable internal fun LoginScreen(busy: Boolean, error: String?, submit: (String) -> Unit) {
    var email by remember { mutableStateOf("") }
    // Editing marks the error outdated; the next request's result replaces it.
    var errorStale by remember { mutableStateOf(false) }
    val emailFocus = remember { FocusRequester() }
    var requested by remember { mutableStateOf(false) }
    AuthFrame {
        // Requests keep the field focused (read-only, not disabled) so a retry needs no extra tap.
        // Like the Apple client, the keyboard isn't raised when sign-in first opens; only once a
        // request has finished. Inside AuthFrame's subcomposition, so the field is attached here.
        LaunchedEffect(busy) {
            if (busy) { requested = true; errorStale = false } else if (requested) runCatching { emailFocus.requestFocus() }
        }
        Text("Welcome to Caper", Modifier.padding(bottom = 4.dp).semantics { heading() }, fontSize = 49.sp, lineHeight = 53.sp, fontWeight = FontWeight.Bold, letterSpacing = (-2.5).sp)
        Text("Enter your email to sign in or create an account.", color = TextMuted, lineHeight = 26.sp)
        Text("Email address", Modifier.padding(top = 20.dp, bottom = 8.dp), fontSize = 14.sp, fontWeight = FontWeight.Bold)
        OutlinedTextField(
            email, { email = it; errorStale = true }, placeholder = { Text("you@example.com") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { if (email.contains('@') && !busy) submit(email) }),
            // Named by the visible "Email address" above it (web: <label for>), not only by its placeholder.
            singleLine = true, readOnly = busy, modifier = Modifier.fillMaxWidth().focusRequester(emailFocus).semantics { contentDescription = "Email address"; contentType = ContentType.EmailAddress },
        )
        if (error != null) SignInError(error, errorStale || busy, PaddingValues(horizontal = 14.dp, vertical = 12.dp))
        PrimaryButton("Email me a code", "Sending…", busy, email.contains('@'), Modifier.align(Alignment.End).padding(top = 12.dp)) { submit(email) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable internal fun VerifyScreen(screen: SessionScreen.Verify, busy: Boolean, error: String?, back: () -> Unit, submit: (String, String) -> Unit, resend: () -> Unit) {
    var code by remember(screen.challengeId) { mutableStateOf("") }
    val exhausted = screen.attemptsRemaining == 0
    val codeFocus = remember { FocusRequester() }
    // Which request is running, so only that control says so.
    var resending by remember { mutableStateOf(false) }
    // Editing marks the error outdated; the next request's result replaces it.
    var errorStale by remember { mutableStateOf(false) }
    LaunchedEffect(busy) { if (busy) errorStale = false else resending = false }
    val sendNewCode = { resending = true; resend() }
    // The resend wait: a minute between codes, or with no resends left the server's wait, which
    // can be hours. Ticks live while either resend control or the limit hint shows.
    var now by remember { mutableLongStateOf(android.os.SystemClock.elapsedRealtime()) }
    LaunchedEffect(screen.sentAt, screen.resendCooldownMillis) {
        while (true) {
            now = android.os.SystemClock.elapsedRealtime()
            val left = screen.sentAt + screen.resendCooldownMillis - now
            if (left <= 0) break
            // Wake when the whole-second countdown next changes.
            delay((left - 1) % 1_000 + 1)
        }
    }
    val secondsLeft = resendSecondsLeft(screen.sentAt, screen.resendCooldownMillis, now)
    // With no resends left, shown in place of both resend controls until the wait ends.
    val limitHint = resendLimitHint(screen.resendsRemaining, secondsLeft)
    AuthFrame {
        LaunchedEffect(busy, screen.challengeId) { if (!busy && !exhausted) runCatching { codeFocus.requestFocus() } }
        Text("Check your email.", Modifier.padding(bottom = 4.dp).semantics { heading() }, fontSize = 49.sp, lineHeight = 53.sp, fontWeight = FontWeight.Bold, letterSpacing = (-2.5).sp)
        Text("We sent a 6-character code to ${screen.email}. It expires in 10 minutes.", color = TextMuted, lineHeight = 26.sp)
        Text("Sign-in code", Modifier.padding(top = 20.dp, bottom = 8.dp), fontSize = 14.sp, fontWeight = FontWeight.Bold)
        // Done submits a complete code, like Continue (and the email field's Send).
        OutlinedTextField(code, { code = it.uppercase().filter { character -> character in "ABCDEFGHJKMNPQRSTWXYZ23456789" }.take(6); errorStale = true }, singleLine = true,
            placeholder = { Text("e.g. ABC234") },
            readOnly = busy, enabled = !exhausted, modifier = Modifier.fillMaxWidth().focusRequester(codeFocus).semantics { contentDescription = "Sign-in code"; contentType = ContentType.SmsOtpCode },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (code.length == 6 && !busy) submit(screen.challengeId, code) }))
        if (error != null) SignInError(error, errorStale || busy, PaddingValues(14.dp))
        if (screen.attemptsRemaining == 1) Text("One try left — double-check your code before continuing.", Modifier.padding(top = 12.dp).semantics { liveRegion = LiveRegionMode.Polite }, fontSize = 14.sp, fontWeight = FontWeight.Bold)
        // Shown after a resend or reused code, announced politely; the new challenge also cleared the field and the attempts.
        val statusNotice = screen.notice ?: if (screen.resends > 0) RESENT_CODE_STATUS else null
        if (statusNotice != null && error == null) Text(statusNotice, Modifier.padding(top = 12.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 14.sp)
        // "Email me a new code" counts as a resend too, and restarts the wait.
        // With no resends left it is hidden while the server's wait runs (as on web), then
        // offered again. Only the request that is running says so: a resend leaves Continue as it was.
        if (exhausted) { if (limitHint == null) PrimaryButton("Email me a new code", "Sending…", busy, true,
            Modifier.align(Alignment.End).padding(top = 12.dp), minWidth = 232.dp, onClick = sendNewCode) }
        else PrimaryButton("Continue", "Checking…", busy && !resending, code.length == 6 && !busy,
            Modifier.align(Alignment.End).padding(top = 12.dp)) { submit(screen.challengeId, code) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(20.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            TextButton(back, enabled = !busy, contentPadding = PaddingValues(vertical = 16.dp), shape = MaterialTheme.shapes.small) { Text("Use a different email", color = TextMuted) }
            // Hidden while "Email me a new code" is shown; with no resends left, the hint
            // replaces it until the server's wait ends.
            if (limitHint != null) Text(limitHint, Modifier.padding(vertical = 16.dp), color = TextMuted, fontSize = 14.sp, style = TabularNumbers)
            else if (!exhausted) {
                val ready = !busy && secondsLeft == 0
                TextButton(sendNewCode, enabled = ready, contentPadding = PaddingValues(vertical = 16.dp), shape = MaterialTheme.shapes.small) {
                    Text(if (resending) "Sending…" else resendLabel(secondsLeft), color = if (ready) TextMuted else TextMuted.copy(alpha = 0.6f), style = TabularNumbers)
                }
            }
        }
    }
}

/** [picture] (Edit profile only) shows and changes your profile picture above the fields. */
@Composable internal fun ProfileScreen(
    account: Account, busy: Boolean, error: String?, close: (() -> Unit)?, picture: (@Composable () -> Unit)? = null,
    pictureChanged: Boolean = false,
    logout: (() -> Unit)? = null,
    loggingOut: Boolean = false,
    submit: (String, String) -> Unit,
) {
    var username by remember(account.id) { mutableStateOf(account.username.orEmpty()) }
    var name by remember(account.id) { mutableStateOf(account.displayName.orEmpty()) }
    val changed = pictureChanged || username.trim() != account.username.orEmpty() || name.trim() != account.displayName.orEmpty()
    var confirmDiscard by remember { mutableStateOf(false) }
    val requestClose = { if (!busy) { if (changed) confirmDiscard = true else close?.invoke() }; Unit }
    // `error` is app-wide: Edit profile shows only its own save's failure, never an earlier one.
    var submitted by remember { mutableStateOf(close == null) }
    val form: @Composable ColumnScope.() -> Unit = {
        if (close == null) Text("Set up your profile", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        if (picture != null) { picture(); HorizontalDivider(color = Border) }
        // Web's field hints (account/ProfileForm.tsx).
        OutlinedTextField(username, { username = normalizeUsername(it) }, label = { Text("Username") }, singleLine = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Next),
            supportingText = { Text("Must be unique across Caper. 3–32 lowercase letters, numbers, or underscores.", color = TextMuted) })
        val nameError = displayNameError(name, account.displayName)
        OutlinedTextField(name, { name = it.codePointTake(64) }, label = { Text("Display name") }, singleLine = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
            isError = nameError != null,
            supportingText = { Text(nameError ?: "This is what people see in conversations.", color = if (nameError != null) ErrorText else TextMuted) })
        Box(Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
            error?.takeIf { submitted }?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.End), verticalAlignment = Alignment.CenterVertically) {
            if (close != null && changed) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(Modifier.size(5.dp).background(Terracotta, CircleShape))
                Text("Unsaved changes", color = TextMuted, fontSize = 12.sp)
            }
            PrimaryButton(if (account.username.isNullOrEmpty()) "Finish setup" else "Save profile", "Saving…", busy, profileValid(username, name, account.displayName) && (close == null || changed),
                minWidth = if (close == null) 200.dp else 148.dp,
                contentPadding = PaddingValues(horizontal = if (close == null) 20.dp else 16.dp, vertical = if (close == null) 16.dp else 8.dp)) { submitted = true; submit(username, name) }
        }
    }
    // Onboarding spaces the form as the Edit profile dialog does.
    if (close == null) AuthFrame {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            form()
            if (logout != null) {
                HorizontalDivider(color = Border)
                TextButton(logout, Modifier.align(Alignment.End), enabled = !busy && !loggingOut, shape = MaterialTheme.shapes.small) {
                    Text(if (loggingOut) "Logging out…" else "Log out", color = TextMuted)
                }
            }
        }
    }
    else CaperDialog("Edit profile", requestClose, busy = busy) { form() }
    if (confirmDiscard) AlertDialog(
        onDismissRequest = { confirmDiscard = false },
        title = { Text("Discard changes?") },
        text = { Text("Your profile changes haven’t been saved.") },
        confirmButton = { TextButton({ confirmDiscard = false; close?.invoke() }, enabled = !busy) { Text("Discard") } },
        dismissButton = { TextButton({ confirmDiscard = false }) { Text("Keep editing") } },
    )
}

@Composable private fun FirstSpaceScreen(state: AppUiState, viewModel: CaperViewModel, openJoinInvite: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val limits = state.limits
    val allowed = limits != null && state.spaces.count { it.ownerId == state.account?.id } < limits.ownedSpaces &&
        state.spaces.count { !it.demo } < limits.totalSpaces
    AuthFrame(viewModel::reportSquishes) {
        ActivityInboxEntry(viewModel) {}
        SquishyCaperMascot(size = 120.dp, onReportSquishes = viewModel::reportSquishes)
        Text("Name your space", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Spacer(Modifier.height(12.dp))
        Text("Pick a name for your space. You can always change it later.", color = TextMuted, fontSize = 12.sp)
        Spacer(Modifier.height(20.dp))
        OutlinedTextField(name, { name = it.codePointTake(80); error = null }, label = { Text("Space name") }, placeholder = { Text("Gaming nights") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        if (!allowed) Text("You have reached your space limit.", color = TextMuted, fontSize = 12.sp)
        (error ?: state.error)?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        Spacer(Modifier.height(16.dp))
        Button({ spaceNameError(name)?.let { error = it } ?: viewModel.createSpace(spaceName(name)) },
            enabled = allowed && !state.busy && name.isNotBlank(), modifier = Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.small, colors = primaryButtonColors(),
        ) { Text(if (state.busy) "Creating…" else "Create space") }
        Spacer(Modifier.height(20.dp))
        HorizontalDivider(color = Border)
        Spacer(Modifier.height(14.dp))
        Text("Have an invite link?", color = TextMuted, fontSize = 12.sp)
        Spacer(Modifier.height(10.dp))
        OutlinedButton(openJoinInvite, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = !state.busy,
            shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
            Icon(painterResource(R.drawable.lucide_link), null, Modifier.size(16.dp), tint = TextMuted)
            Spacer(Modifier.width(8.dp))
            Text("Join with invite link", color = Text)
        }
        Spacer(Modifier.height(16.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            TextButton(viewModel::openSelfDirect, enabled = !state.busy && !state.loggingOut, shape = MaterialTheme.shapes.small) {
                Text("Open direct messages", color = TextMuted)
            }
            TextButton(viewModel::logout, enabled = !state.loggingOut, shape = MaterialTheme.shapes.small) {
                Text(if (state.loggingOut) "Logging out…" else "Log out", color = TextMuted)
            }
        }
    }
}

@Composable private fun CreateSpaceDialog(busy: Boolean, serverError: String?, clearError: () -> Unit, viewModel: CaperViewModel, joined: () -> Unit, close: () -> Unit, create: (String) -> Unit) {
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    // The app-wide error is this dialog's once it has submitted; editing clears it.
    var submitted by remember { mutableStateOf(false) }
    // "Join with invite link" takes this dialog's place in the same window, so nothing flashes between them.
    var joining by remember { mutableStateOf(false) }
    val join = remember { JoinInviteState(null) }
    CaperDialog(if (joining) join.title else "Create a space", close, busy = busy || (joining && join.checking)) {
        if (joining) JoinInviteContent(join, busy, viewModel, focus = true, joined, close) else {
            val field = remember { FocusRequester() }
            LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
            // Web validates on submit and says why (spaces/client.ts spaceNameError).
            fun submit() { spaceNameError(name)?.let { error = it } ?: run { submitted = true; create(spaceName(name)) } }
            OutlinedTextField(name, { name = it.codePointTake(80); error = null; if (submitted && serverError != null) clearError() }, label = { Text("Space name") }, placeholder = { Text("Gaming nights") },
                modifier = Modifier.fillMaxWidth().focusRequester(field), singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { if (!busy) submit() }))
            (error ?: serverError?.takeIf { submitted })?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
            DialogActions(close, "Create space", busy, pendingLabel = "Creating…") { submit() }
            // Web's "Have an invite link?" beneath Create a space, like Discord's Join a Server.
            HorizontalDivider(color = Border)
            SelectionContainer { Text("Have an invite link?", color = TextMuted, fontSize = 12.sp) }
            OutlinedButton({ if (submitted && serverError != null) clearError(); joining = true }, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = !busy,
                shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
                Icon(painterResource(R.drawable.lucide_link), null, Modifier.size(16.dp), tint = TextMuted); Spacer(Modifier.width(8.dp)); Text("Join with invite link", color = Text)
            }
        }
    }
}

/**
 * New message (web's StartDirectDialog): one person opens a DM; adding more ([GROUP_MEMBER_LIMIT] with you) starts a group.
 * Each chosen person is a pill inside the To field, ahead of the text. [people] suggests usernames (`/api/people`, refreshed
 * by [loadPeople] on open); the lookup stays exact. A group with exactly the chosen people offers [open] it or Start a new group.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable private fun StartDirectDialog(
    state: AppUiState, busy: Boolean, people: List<MentionCandidate>, loadPeople: () -> Unit, close: () -> Unit,
    lookup: (String, (Person) -> Unit, (String) -> Unit) -> Unit,
    open: (DirectConversation) -> Unit,
    startGroup: (List<String>, Boolean, (String) -> Unit) -> Unit,
    start: (String, (String) -> Unit) -> Unit,
) {
    // The text after the pills: the next username being typed.
    var username by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    // Everyone chosen so far, each a pill inside the field ahead of the text.
    var chosen by remember { mutableStateOf(emptyList<Person>()) }
    // The typed username is being looked up (Finding…), and the conversation opens once that lookup is done.
    var finding by remember { mutableStateOf(false) }
    var openWhenFound by remember { mutableStateOf(false) }
    // An existing group has exactly these people: open it, or start another.
    var existing by remember { mutableStateOf<DirectConversation?>(null) }
    val account = state.account
    val self = account?.id
    // A self-DM is allowed, and the group endpoint drops you, so only the others count.
    val you = account?.let { a -> a.username?.let { Person(a.id, it, a.displayName ?: it, a.avatarId, a.avatarAsset, a.avatarUrl) } }
    val field = remember { FocusRequester() }
    val full = chosen.size >= GROUP_MEMBER_LIMIT - 1
    val working = busy || finding
    val pending = username.takeIf(::usernameValid)
    val others = chosen.count { it.id != self } + if (pending != null && pending != you?.username && chosen.none { it.username == pending }) 1 else 0
    val group = others > 1
    fun edited() { error = null; existing = null }
    fun known(name: String) = you?.takeIf { it.username == name } ?: state.people?.firstOrNull { it.username == name }
    fun add(person: Person) {
        if (!full && chosen.none { it.id == person.id }) chosen = chosen + person
        username = ""; edited()
        runCatching { field.requestFocus() }
    }
    fun remove(person: Person) { chosen = chosen.filter { it.id != person.id }; edited() }
    fun openChosen() {
        if (chosen.isEmpty()) return
        error = null
        val people = chosen.filter { it.id != self }
        if (people.size <= 1) { start((people.singleOrNull() ?: chosen.first()).username) { error = it }; return }
        val match = self?.let { groupWith(state.directConversations, people.map { it.id } + it) }
        if (match != null) existing = match else startGroup(people.map { it.username }, false) { error = it }
    }
    // The typed username becomes a pill: a known person, otherwise the exact lookup. [open] then opens the conversation.
    fun resolve(open: Boolean) {
        if (!usernameValid(username)) { error = "Enter an exact valid username."; return }
        val match = known(username)
        if (match != null) { add(match); if (open) openChosen(); return }
        error = null; finding = true
        lookup(username, { finding = false; add(it); openWhenFound = open }, { finding = false; error = it })
    }
    fun submit() { if (!working) { if (username.isNotEmpty()) resolve(open = true) else openChosen() } }
    // Enter/Done: a typed username becomes a pill; an empty field opens the conversation.
    fun enter() { if (!working) { if (username.isNotEmpty()) resolve(open = false) else openChosen() } }
    // The lookup's own request must finish before the conversation opens, or its end would clear the opening state.
    LaunchedEffect(openWhenFound, busy) { if (openWhenFound && !busy) { openWhenFound = false; openChosen() } }
    LaunchedEffect(Unit) { loadPeople() }
    CaperDialog("New message", close, busy = busy, description = "Message one person, or add more to start a group of up to 10.") {
        LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
        // The field is read-only while the conversation opens, so suggestions wait too.
        val suggestions = if (working || full) emptyList() else people.filter { candidate -> chosen.none { it.username == candidate.username } }
        UsernameSuggestions(username, { username = it; edited(); resolve(open = false) }, suggestions) { suggestionKeys, imeAction ->
            // A token field styled like OutlinedTextField: the pills, then the text input in the remaining width.
            val interactions = remember { MutableInteractionSource() }
            val focused by interactions.collectIsFocusedAsState()
            val colors = MaterialTheme.colorScheme
            FlowRow(
                Modifier.fillMaxWidth().heightIn(min = OutlinedTextFieldDefaults.MinHeight)
                    .border(if (focused) OutlinedTextFieldDefaults.FocusedBorderThickness else OutlinedTextFieldDefaults.UnfocusedBorderThickness,
                        if (focused) colors.primary else colors.outline, OutlinedTextFieldDefaults.shape)
                    .pointerInput(Unit) { detectTapGestures { runCatching { field.requestFocus() } } }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text("To", color = TextMuted, fontSize = 14.sp)
                chosen.forEach { person ->
                    key(person.id) {
                        Surface(Modifier.entrance(MOTION_FAST, dy = 4.dp), color = SurfaceRaised, shape = CircleShape, border = BorderStroke(1.dp, Border)) {
                            Row(Modifier.height(28.dp).padding(start = 4.dp, end = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                                Avatar(person.displayName, 20.dp, avatarId = person.avatarId, avatarAsset = person.avatarAsset, avatarUrl = person.avatarUrl)
                                Spacer(Modifier.width(6.dp))
                                Text(person.displayName, Modifier.widthIn(max = 160.dp), color = Text, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                val removeInteractions = remember { MutableInteractionSource() }
                                Box(Modifier.padding(start = 2.dp).size(24.dp).clip(CircleShape)
                                    .clickable(interactionSource = removeInteractions, indication = ripple(), enabled = !working, role = Role.Button) { remove(person) }
                                    .semantics { contentDescription = "Remove ${person.displayName}" }, contentAlignment = Alignment.Center) {
                                    Icon(painterResource(R.drawable.lucide_x), null, Modifier.size(14.dp).iconMotion(IconMotion.Close, removeInteractions), tint = TextMuted)
                                }
                            }
                        }
                    }
                }
                val placeholder = when { full -> "Groups hold up to 10 people"; chosen.isEmpty() -> "@username"; else -> "Add someone else" }
                BasicTextField(username, { username = normalizeUsername(it); edited() },
                    Modifier.weight(1f).widthIn(min = 120.dp).focusRequester(field).then(suggestionKeys).onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when (event.key) {
                            // Hardware keys only: on-screen keyboards delete through the IME without a key event.
                            Key.Backspace -> (username.isEmpty() && chosen.isNotEmpty() && !working).also { if (it) remove(chosen.last()) }
                            Key.Enter, Key.NumPadEnter -> (event.nativeKeyEvent.flags and android.view.KeyEvent.FLAG_SOFT_KEYBOARD == 0).also { if (it) enter() }
                            else -> false
                        }
                    }.semantics { contentDescription = "To" },
                    readOnly = working || full, singleLine = true, textStyle = TextStyle(color = Text, fontSize = 16.sp),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { imeAction(::enter) }),
                    interactionSource = interactions, cursorBrush = SolidColor(colors.primary),
                    decorationBox = { inner ->
                        Box(Modifier.heightIn(min = 28.dp), contentAlignment = Alignment.CenterStart) {
                            if (username.isEmpty()) Text(placeholder, color = TextMuted, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            inner()
                        }
                    })
            }
        }
        Box(Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }) {
            val shownExisting = existing
            when {
                error != null -> Text(error!!, color = ErrorText, fontSize = 12.sp)
                shownExisting != null -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("You already have a group with these people.", color = TextMuted, fontSize = 12.sp)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton({ open(shownExisting) }, enabled = !busy, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) {
                            Text("Open ${shownExisting.title}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        OutlinedButton({ startGroup(chosen.filter { it.id != self }.map { it.username }, true) { error = it } }, enabled = !busy, shape = MaterialTheme.shapes.small,
                            border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) { Text("Start a new group") }
                    }
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }; Spacer(Modifier.width(8.dp))
            Button(::submit, enabled = !working && (chosen.isNotEmpty() || pending != null), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                PendingLabel(if (group) "Start group" else "Open conversation", if (finding) "Finding…" else "Opening…", working)
            }
        }
    }
}

/** A group DM's name and members (web's GroupSettingsDialog). Any member renames and adds; only the owner removes. */
@Composable private fun GroupSettingsDialog(state: AppUiState, conversation: DirectConversation, viewModel: CaperViewModel, close: () -> Unit, leave: () -> Unit) {
    val group = conversation.group ?: return
    val self = state.account?.id
    val owner = group.ownerId == self
    var name by remember { mutableStateOf(group.name.orEmpty()) }
    var username by remember { mutableStateOf("") }
    // What is saving: "name", "add", or the member being removed.
    var pending by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val full = group.members.size >= GROUP_MEMBER_LIMIT
    LaunchedEffect(Unit) { viewModel.refreshPeople() }
    val suggestions = remember(state.people, group.members, self) {
        directCandidates(state.people?.filter { person -> group.members.none { it.id == person.id } }, self)
    }
    fun run(key: String, task: (done: () -> Unit, failed: (String) -> Unit) -> Unit) {
        if (pending != null) return
        pending = key; error = null
        task({ pending = null; if (key == "add") username = "" }, { pending = null; error = it })
    }
    val unchanged = name.trim() == group.name.orEmpty()
    fun rename() { if (!unchanged) run("name") { done, failed -> viewModel.renameGroup(conversation, name, done, failed) } }
    fun add() {
        if (!usernameValid(username)) { error = "Use 3–32 lowercase letters, numbers, or underscores."; return }
        run("add") { done, failed -> viewModel.addGroupMember(conversation, username, done, failed) }
    }
    CaperDialog("Group settings", close, wide = true, busy = pending != null) {
        OutlinedTextField(name, { name = it.codePointTake(80) }, label = { Text("Group name") },
            placeholder = { if (group.name == null) Text(group.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            enabled = pending == null, modifier = Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { rename() }))
        Text("Leave it empty to show members’ names. Everyone in the group sees it.", color = TextMuted, fontSize = 11.sp)
        Button(::rename, enabled = pending == null && !unchanged, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
            PendingLabel("Save name", "Saving…", pending == "name")
        }
        HorizontalDivider(color = Border)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Members", Modifier.weight(1f).semantics { heading() }, fontSize = 13.sp, fontWeight = FontWeight.Bold)
            Text("${group.members.size} of $GROUP_MEMBER_LIMIT", color = TextMuted, fontSize = 12.sp, style = TabularNumbers)
        }
        UsernameSuggestions(username, { username = it; error = null }, if (pending != null || full) emptyList() else suggestions) { suggestionKeys, imeAction ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(username, { username = normalizeUsername(it); error = null },
                    label = { Text(if (full) "Groups hold up to 10 people" else "Add by username") }, enabled = pending == null && !full,
                    modifier = Modifier.weight(1f).then(suggestionKeys), singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { imeAction { add() } }))
                Spacer(Modifier.width(8.dp))
                Button(::add, enabled = pending == null && !full && username.isNotEmpty(), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                    PendingLabel("Add", "Adding…", pending == "add")
                }
            }
        }
        Text("You can add people you already have a DM with.", color = TextMuted, fontSize = 11.sp)
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        group.members.forEach { member ->
            key(member.id) {
                Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
                    Avatar(member.displayName, 30.dp, avatarId = member.avatarId, avatarAsset = member.avatarAsset, avatarUrl = member.avatarUrl); Spacer(Modifier.width(9.dp))
                    Column(Modifier.weight(1f)) {
                        Text(member.displayName, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        Text("@${member.username}${if (member.id == group.ownerId) " · Owner" else ""}${if (member.id == self) " · You" else ""}", color = TextMuted, fontSize = 10.sp)
                    }
                    if (owner && member.id != self) TextButton({ run(member.id) { done, failed -> viewModel.removeGroupMember(conversation, member, done, failed) } },
                        Modifier.semantics { contentDescription = "Remove ${member.displayName} from the group" }, enabled = pending == null, shape = MaterialTheme.shapes.small) {
                        PendingLabel("Remove", "Removing…", pending == member.id)
                    }
                }
            }
        }
        HorizontalDivider(color = Border)
        OutlinedButton(leave, enabled = pending == null, shape = MaterialTheme.shapes.small, colors = ButtonDefaults.outlinedButtonColors(contentColor = ErrorText), border = BorderStroke(1.dp, Danger)) {
            Icon(painterResource(R.drawable.lucide_log_out), null, Modifier.size(16.dp)); Spacer(Modifier.width(8.dp)); Text("Leave group")
        }
    }
}

/** Confirms leaving a group. Your messages stay; someone in it can add you back. */
@Composable private fun LeaveGroupDialog(conversation: DirectConversation, viewModel: CaperViewModel, close: () -> Unit) {
    var pending by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    ConfirmDialog("Leave ${conversation.title}?", "You’ll stop getting its messages and it leaves your list. Your messages stay, and anyone in the group can add you back.",
        "Leave group", pending, close, pendingLabel = "Leaving…", error = error, focusCancel = true) {
        pending = true; error = null
        viewModel.leaveGroup(conversation, { pending = false; close() }) { pending = false; error = it }
    }
}

@Composable private fun CreateChannelDialog(detail: SpaceDetail, initialCategory: String?, busy: Boolean, serverError: String?, clearError: () -> Unit, close: () -> Unit, create: (String, Boolean, String?) -> Unit) {
    var name by remember { mutableStateOf("") }; var private by remember { mutableStateOf(false) }
    var category by remember { mutableStateOf(initialCategory?.takeIf { id -> detail.categories.any { it.id == id } }) }
    var error by remember { mutableStateOf<String?>(null) }
    var submitted by remember { mutableStateOf(false) }
    CaperDialog("Create a channel", close, busy = busy) {
        val field = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
        fun submit() { channelNameError(name.removeSuffix("-"))?.let { error = it } ?: run { submitted = true; create(name.removeSuffix("-"), private, category) } }
        OutlinedTextField(name, { name = normalizeChannelName(it); error = null; if (submitted && serverError != null) clearError() }, label = { Text("Channel name") }, placeholder = { Text("project-updates") },
            leadingIcon = { Icon(painterResource(if (private) R.drawable.lucide_lock_keyhole else R.drawable.lucide_hash), null, Modifier.size(18.dp)) },
            modifier = Modifier.fillMaxWidth().focusRequester(field), singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (!busy && name.removeSuffix("-").isNotEmpty()) submit() }))
        Text("Channels are where conversations happen around a topic. Use a name that is easy to find and understand.", color = TextMuted, fontSize = 12.sp, lineHeight = 18.sp)
        CategoryPicker(detail.categories, category, enabled = !busy) { category = it }
        PrivacyToggle(private, detail.space.name) { private = it }
        (error ?: serverError?.takeIf { submitted })?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        DialogActions(close, "Create channel", busy, pendingLabel = "Creating…", canSubmit = name.removeSuffix("-").isNotEmpty()) { submit() }
    }
}

@Composable private fun InvitePeopleDialog(state: AppUiState, detail: SpaceDetail, viewModel: CaperViewModel, initialChannelId: String?, close: () -> Unit) {
    LaunchedEffect(detail.space.id) { viewModel.loadSpaceInvitations(); viewModel.refreshPeople() }
    CaperDialog("Invite people to ${detail.space.name}", close, wide = true, busy = state.busy) {
        state.error?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        DefaultInviteLinkSection(state, detail, viewModel, initialChannelId)
        HorizontalDivider(color = Border)
        InviteManager(detail.members, state.pendingSpaceInvitations, state.busy, viewModel::addSpaceMember,
            {}, viewModel::cancelSpaceInvitation, channel = false,
            suggestions = spaceInviteCandidates(state.people, detail.members, state.pendingSpaceInvitations), inviteOnly = true)
    }
}

@Composable private fun ManageSpaceDialog(state: AppUiState, detail: SpaceDetail, viewModel: CaperViewModel, close: () -> Unit) {
    var name by remember(detail.space.id) { mutableStateOf(detail.space.name) }
    var nameError by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var confirmingDelete by remember { mutableStateOf(false) }
    var removing by remember(detail.space.id) { mutableStateOf<Member?>(null) }
    // Each section follows your space bits (docs/media.md "Space permissions"); deleting the space is the owner's alone.
    val bits = state.spaceBits
    val accountId = state.account?.id
    val isOwner = accountId != null && accountId == detail.space.ownerId
    val manageSpace = bits.holds(Permission.MANAGE_SPACE)
    val canInvite = bits.holds(Permission.CREATE_INVITES)
    val seesInvites = canInvite || bits and (Permission.MANAGE_INVITES or Permission.VIEW_SETTINGS) != 0L
    val rank = detail.rankOf(accountId)
    // Invite suggestions come from `/api/people`; the previous list stays while it refreshes.
    LaunchedEffect(detail.space.id) { if (seesInvites) viewModel.loadSpaceInvitations(); if (canInvite) viewModel.refreshPeople() }
    CaperDialog("Manage space", close, wide = true, description = if (isOwner) "You own this space." else "What you can change here follows your roles.") {
        state.error?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        if (manageSpace) {
        SpaceIconSection(state, detail, viewModel)
        HorizontalDivider(color = Border)
        SpaceEmojiSection(state, detail.space.id, viewModel)
        HorizontalDivider(color = Border)
        val canRename = !state.busy && name.isNotBlank() && name.trim() != detail.space.name
        // Web validates on submit and says why (spaces/client.ts spaceNameError); Done saves too.
        fun rename() { spaceNameError(name)?.let { nameError = it } ?: viewModel.renameSpace(name) }
        OutlinedTextField(name, { name = it.codePointTake(80); nameError = null; if (state.error != null) viewModel.clearError() }, label = { Text("Space name") }, placeholder = { Text("Gaming nights") },
            modifier = Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { if (canRename) rename() }))
        nameError?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        Button(::rename, enabled = canRename, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Save name") }
        HorizontalDivider(color = Border)
        }
        if (canInvite) { InviteLinkSettingsDisclosure(state, detail, viewModel); HorizontalDivider(color = Border) }
        if (bits.holds(Permission.MANAGE_INVITES)) { VanityLinkSection(state, detail, viewModel); HorizontalDivider(color = Border) }
        if (manageSpace) { JoinMessageSection(detail, viewModel); HorizontalDivider(color = Border) }
        if (bits and (Permission.MANAGE_ROLES or Permission.VIEW_SETTINGS) != 0L) { RolesSection(state, detail, viewModel); HorizontalDivider(color = Border) }
        if (seesInvites || bits.holds(Permission.REMOVE_MEMBERS)) {
            InviteManager(detail.members, state.pendingSpaceInvitations, state.busy, viewModel::addSpaceMember,
                { removing = it }, viewModel::cancelSpaceInvitation, channel = false,
                suggestions = spaceInviteCandidates(state.people, detail.members, state.pendingSpaceInvitations),
                canAdd = canInvite, canCancel = bits.holds(Permission.MANAGE_INVITES), showPending = seesInvites,
                // Remove members: only people whose highest role is below yours (display only; the server decides).
                canRemove = { member -> bits.holds(Permission.REMOVE_MEMBERS) && detail.rankOf(member.id) < rank })
            HorizontalDivider(color = Border)
        }
        if (bits.holds(Permission.VIEW_AUDIT_LOG)) { AuditLogSection(detail, viewModel); HorizontalDivider(color = Border) }
        if (isOwner) DangerZone("Delete space", "Delete this space and all its channels for every member.", state.busy) { confirmingDelete = true }
    }
    if (confirmingDelete) ConfirmDialog("Delete space", "Delete ${detail.space.name} for everyone? All its channels and their messages will disappear from the space. This cannot be undone.", "Delete space", state.busy, { confirmingDelete = false }, error = state.error) { viewModel.deleteCurrentSpace { close() } }
    // Manage space stays open behind the confirmation, with the member gone once it succeeds.
    removing?.let { member ->
        key(member.id) {
            ConfirmDialog("Remove ${member.displayName}?", "They’ll lose access to ${detail.space.name} and its channels. You can invite them again later.", "Remove", state.busy,
                { removing = null }, pendingLabel = "Removing…", error = state.error, focusCancel = true) { viewModel.removeSpaceMember(member) { removing = null } }
        }
    }
}

@Composable private fun InvitationDialog(space: Space, busy: Boolean, error: String?, close: () -> Unit, accept: () -> Unit, decline: () -> Unit) {
    // Which answer is being sent: only that button says so.
    var accepting by remember(space.id) { mutableStateOf<Boolean?>(null) }
    CaperDialog("You’re invited!", close, titleIcon = R.drawable.incoming_envelope) {
        Text("Join ${space.name}?", fontSize = 20.sp, fontWeight = FontWeight.Bold)
        space.inviter?.let { Text("${it.displayName} (@${it.username}) invited you.", color = TextMuted) }
        error?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            OutlinedButton({ accepting = false; decline() }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralOutlinedButtonColors()) {
                PendingLabel("Decline", "Declining…", busy && accepting == false)
            }
            Spacer(Modifier.width(8.dp))
            Button({ accepting = true; accept() }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                PendingLabel("Accept", "Accepting…", busy && accepting == true)
            }
        }
    }
}

@Composable internal fun InviteManager(
    members: List<Member>, pending: List<Member>, busy: Boolean, add: (String, () -> Unit, (String) -> Unit) -> Unit,
    remove: (Member) -> Unit, cancel: (Member) -> Unit, channel: Boolean, suggestions: List<MentionCandidate>,
    inviteOnly: Boolean = false,
    /** Invite by username, cancel pending invitations, list them, and remove a given member; each from the viewer's bits. */
    canAdd: Boolean = true, canCancel: Boolean = true, showPending: Boolean = true, canRemove: (Member) -> Boolean = { true },
) {
    if (canAdd) Text("Invite", fontSize = 13.sp, fontWeight = FontWeight.Bold)
    if (showPending) Text("Pending invitations", fontSize = 13.sp, fontWeight = FontWeight.Bold)
    if (showPending && pending.isEmpty()) Text("No pending invitations.", color = TextMuted, fontSize = 11.sp)
    if (showPending) pending.forEach { member ->
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(member.displayName, 30.dp, avatarId = member.avatarId, avatarAsset = member.avatarAsset, avatarUrl = member.avatarUrl); Spacer(Modifier.width(9.dp))
            Column(Modifier.weight(1f)) {
                Text(member.displayName, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                Text("@${member.username}", color = TextMuted, fontSize = 10.sp)
            }
            if (canCancel) TextButton({ cancel(member) }, enabled = !busy, shape = MaterialTheme.shapes.small) { Text("Cancel", color = ErrorText) }
        }
    }
    MemberManager(members, pending, busy, add, remove, channel, suggestions, heading = "Members", action = "Invite", inviteOnly = inviteOnly,
        canAdd = canAdd, canRemove = canRemove)
}

@Composable private fun ManageChannelDialog(state: AppUiState, channel: Channel, viewModel: CaperViewModel, close: () -> Unit) {
    var name by remember(channel.id) { mutableStateOf(channel.name) }; var private by remember(channel.id) { mutableStateOf(channel.private) }
    var confirmingDelete by remember { mutableStateOf(false) }
    var removing by remember(channel.id) { mutableStateOf<Member?>(null) }
    // A category the space no longer lists counts as none (web).
    val liveCategory = state.selectedSpace?.categoryOf(channel)?.id
    var category by remember(channel.id) { mutableStateOf(liveCategory) }
    // Editing follows Manage channels; grants and Permissions show with View settings or Manage roles, and change with Manage roles.
    val bits = state.spaceBits
    val manageChannels = bits.holds(Permission.MANAGE_CHANNELS)
    val manageRoles = bits.holds(Permission.MANAGE_ROLES)
    val seesPermissions = manageRoles || bits.holds(Permission.VIEW_SETTINGS)
    LaunchedEffect(channel.id, channel.private) { if (channel.private && seesPermissions) viewModel.loadChannelGrants(channel) }
    val dirty = name.removeSuffix("-") != channel.name || private != channel.private || category != liveCategory
    // Keep the sticky save bar's footprint stable while hiding clean controls.
    CaperDialog("Channel settings", close, wide = true, footer = {
        val hiddenSemantics = if (dirty) Modifier else Modifier.clearAndSetSemantics { }
        Row(Modifier.fillMaxWidth().then(hiddenSemantics).graphicsLayer { alpha = if (dirty) 1f else 0f }.background(Blackout).padding(horizontal = 22.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("You have unsaved changes.", Modifier.weight(1f), fontSize = 12.sp)
            OutlinedButton({ name = channel.name; private = channel.private; category = liveCategory }, enabled = dirty && !state.busy, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) { Text("Reset") }
            Spacer(Modifier.width(8.dp))
            Button({ viewModel.updateChannel(channel, name.removeSuffix("-"), private, category) }, enabled = dirty && !state.busy && channelNameError(name.removeSuffix("-")) == null, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel("Save changes", "Saving…", state.busy) }
        }
    }) {
        state.error?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        if (manageChannels) {
            OutlinedTextField(name, { name = normalizeChannelName(it); if (state.error != null) viewModel.clearError() }, label = { Text("Channel name") }, placeholder = { Text("project-updates") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
            CategoryPicker(state.selectedSpace?.categories.orEmpty(), category, enabled = !state.busy) { category = it }
            PrivacyToggle(private, state.selectedSpace?.space?.name ?: "this space", stableSwitch = true) { private = it }
        } else Text("#${channel.name}", fontSize = 15.sp, fontWeight = FontWeight.Bold)
        if (channel.private && seesPermissions) {
            HorizontalDivider(color = Border)
            val (grants, invited) = state.channelGrantsFor(channel.id)
            InviteManager(grants, invited, state.busy, { username, done, failed -> viewModel.addChannelGrant(channel, username, done, failed) },
                { removing = it }, { viewModel.cancelChannelInvitation(channel, it) }, channel = true,
                suggestions = channelGrantCandidates(state.selectedSpace?.members.orEmpty(), state.account?.id ?: state.chatAuthorId, grants, invited),
                canAdd = manageRoles, canCancel = manageRoles, canRemove = { manageRoles })
        }
        state.selectedSpace?.takeIf { seesPermissions && !it.space.demo }?.let { detail ->
            HorizontalDivider(color = Border)
            ChannelPermissionsSection(state, channel, detail, viewModel)
        }
        if (manageChannels) {
            HorizontalDivider(color = Border)
            DangerZone("Delete channel", "Delete this channel for everyone in the space.", state.busy) { confirmingDelete = true }
        }
    }
    if (confirmingDelete) ConfirmDialog("Delete channel", "Delete #${channel.name} for everyone? This channel and its messages will disappear from the space. This cannot be undone.", "Delete channel", state.busy, { confirmingDelete = false }, error = state.error) { viewModel.deleteChannel(channel) { close() } }
    removing?.let { member ->
        key(member.id) {
            ConfirmDialog("Remove ${member.displayName} from #${channel.name}?", "They’ll lose access to this private channel. You can add them again later.", "Remove", state.busy,
                { removing = null }, pendingLabel = "Removing…", error = state.error, focusCancel = true) { viewModel.removeChannelGrant(channel, member) { removing = null } }
        }
    }
}

/** Web's CategorySelect: "No category" or one of the space's categories; absent while the space has none. */
@Composable private fun CategoryPicker(categories: List<ChannelCategory>, value: String?, enabled: Boolean, changed: (String?) -> Unit) {
    if (categories.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    val chosen = categories.firstOrNull { it.id == value }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Category", fontSize = 13.sp, fontWeight = FontWeight.Bold)
        Box {
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small).border(1.dp, Border, MaterialTheme.shapes.small)
                .clickable(enabled = enabled, role = Role.DropdownList) { open = true }
                .semantics(mergeDescendants = true) { contentDescription = "Category"; stateDescription = chosen?.let(::categoryLabel) ?: "No category" }
                .padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                chosen?.emoji?.let { EmojiImage(it, null, Modifier.size(18.dp)) }
                Text(chosen?.name ?: "No category", Modifier.weight(1f), fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(16.dp), tint = TextMuted)
            }
            DropdownMenu(open, { open = false }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                DropdownMenuItem({ Text("No category", fontSize = 13.sp) }, { open = false; changed(null) }, leadingIcon = { MenuItemIcon(R.drawable.lucide_folder) })
                categories.forEach { category ->
                    DropdownMenuItem(
                        text = { Text(category.name, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        onClick = { open = false; changed(category.id) },
                        leadingIcon = { category.emoji?.let { EmojiImage(it, null, Modifier.size(18.dp)) } ?: MenuItemIcon(R.drawable.lucide_folder) },
                        modifier = Modifier.semantics(mergeDescendants = true) { contentDescription = categoryLabel(category) },
                    )
                }
            }
        }
    }
}

/** Web's option text: "emoji name", or the name alone. */
internal fun categoryLabel(category: ChannelCategory): String = category.emoji?.let { "$it ${category.name}" } ?: category.name

/** Web's CategoryDialog: creates a category, or edits or deletes [category]; a name and an optional emoji. */
@Composable private fun CategoryDialog(state: AppUiState, category: ChannelCategory?, viewModel: CaperViewModel, close: () -> Unit) {
    var name by remember { mutableStateOf(category?.name.orEmpty()) }
    var emoji by remember { mutableStateOf(category?.emoji) }
    var error by remember { mutableStateOf<String?>(null) }
    var submitted by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    var confirmingDelete by remember { mutableStateOf(false) }
    val title = if (category == null) "Create a category" else "Edit category"
    CaperDialog(title, close, busy = state.busy, description = "Group related channels under a heading in the sidebar.") {
        val field = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
        fun submit() {
            if (name.isBlank()) { error = "Enter a category name."; return }
            submitted = true
            viewModel.saveCategory(category, name.trim(), emoji) { close() }
        }
        OutlinedTextField(name, { name = it.codePointTake(50); error = null; if (submitted && state.error != null) viewModel.clearError() },
            label = { Text("Category name") }, placeholder = { Text("Projects") },
            leadingIcon = {
                val interactions = remember { MutableInteractionSource() }
                IconButton({ picking = true }, enabled = !state.busy, interactionSource = interactions) {
                    val shown = emoji
                    if (shown != null) EmojiImage(shown, "Change emoji", Modifier.size(20.dp))
                    else Icon(painterResource(R.drawable.lucide_smile), "Add emoji", Modifier.size(18.dp).iconMotion(IconMotion.Emoji, interactions), tint = TextMuted)
                }
            },
            trailingIcon = emoji.let { shown -> if (shown != null) { {
                val interactions = remember { MutableInteractionSource() }
                IconButton({ emoji = null }, enabled = !state.busy, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Remove emoji $shown", Modifier.size(16.dp).iconMotion(IconMotion.Close, interactions), tint = TextMuted) }
            } } else null },
            modifier = Modifier.fillMaxWidth().focusRequester(field), singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (!state.busy) submit() }))
        (error ?: state.error?.takeIf { submitted && !confirmingDelete })?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
        DialogActions(close, if (category == null) "Create category" else "Save", state.busy, pendingLabel = if (category == null) "Creating…" else "Saving…", canSubmit = name.isNotBlank()) { submit() }
        if (category != null) {
            HorizontalDivider(color = Border)
            DangerZone("Delete category", "Its channels stay in the space, listed without a category.", state.busy) { confirmingDelete = true }
        }
    }
    if (picking) EmojiPicker({ picking = false }, title = "Choose emoji") { picking = false; emoji = it; error = null }
    if (category != null && confirmingDelete) ConfirmDialog("Delete category", "Delete ${category.name} for everyone? Its channels stay, listed without a category.", "Delete category", state.busy,
        { confirmingDelete = false }, error = state.error, focusCancel = true) { viewModel.deleteCategory(category) { confirmingDelete = false; close() } }
}

/**
 * Web's MemberManager: exact-username invite (with [suggestions] for the username), kept until it is sent,
 * then "@username · Owner" rows.
 */
@Composable private fun MemberManager(
    members: List<Member>, invitations: List<Member>, busy: Boolean, add: (String, () -> Unit, (String) -> Unit) -> Unit, remove: (Member) -> Unit,
    channel: Boolean, suggestions: List<MentionCandidate>, heading: String = "Members", action: String = "Add",
    inviteOnly: Boolean = false, canAdd: Boolean = true, canRemove: (Member) -> Boolean = { true },
) {
    var username by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var success by remember { mutableStateOf<String?>(null) }
    if (!inviteOnly) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(heading, fontSize = 13.sp, fontWeight = FontWeight.Bold)
        Surface(color = SurfaceRaised, shape = CircleShape) { Text(members.size.toString(), Modifier.padding(horizontal = 6.dp, vertical = 2.dp), color = TextMuted, fontSize = 10.sp) }
    }
    if (canAdd) UsernameSuggestions(username, { username = it; error = null; success = null }, suggestions) { field, imeAction ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            val submitMember = {
                success = null
                error = memberInviteError(username, members, invitations, channel)
                if (error == null) add(username, { username = ""; success = "Invitation sent. They must accept before joining." }, { error = memberAddError(it) })
            }
            OutlinedTextField(username, { username = normalizeUsername(it); error = null; success = null }, label = { Text("Exact username") }, modifier = Modifier.weight(1f).then(field), singleLine = true,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { imeAction { if (!busy) submitMember() } }))
            Spacer(Modifier.width(8.dp))
            Button(submitMember, enabled = !busy, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text(action) }
        }
    }
    success?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 12.sp) }
    error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
    if (!inviteOnly) members.forEach { member ->
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(member.displayName, 30.dp, avatarId = member.avatarId, avatarAsset = member.avatarAsset, avatarUrl = member.avatarUrl); Spacer(Modifier.width(9.dp))
            Column(Modifier.weight(1f)) {
                Text(member.displayName, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                Text("@${member.username}${if (member.owner) " · Owner" else ""}", color = TextMuted, fontSize = 10.sp)
            }
            // The owner can't be removed.
            if (!member.owner && canRemove(member)) TextButton({ remove(member) }, enabled = !busy, shape = MaterialTheme.shapes.small) { Text("Remove", color = ErrorText) }
        }
    }
}

@Composable private fun DangerZone(title: String, body: String, busy: Boolean, delete: () -> Unit) {
    Text(title, fontSize = 13.sp, fontWeight = FontWeight.Bold)
    Text(body, color = TextMuted, fontSize = 11.sp)
    OutlinedButton(delete, enabled = !busy, shape = MaterialTheme.shapes.small, colors = ButtonDefaults.outlinedButtonColors(contentColor = ErrorText), border = BorderStroke(1.dp, Danger)) {
        Icon(painterResource(R.drawable.lucide_trash_2), null, Modifier.size(16.dp))
        Spacer(Modifier.width(8.dp))
        Text(title)
    }
}

internal fun canEditRejectedMessage(draft: String, rejectedText: String): Boolean =
    draft.isBlank() || draft == rejectedText

@Composable private fun PrivacyToggle(value: Boolean, spaceName: String, stableSwitch: Boolean = false, changed: (Boolean) -> Unit) = Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).toggleable(value, role = Role.Switch) { changed(it) }.padding(horizontal = 12.dp), verticalAlignment = if (stableSwitch) Alignment.Top else Alignment.CenterVertically) {
    Icon(painterResource(R.drawable.lucide_lock_keyhole), null, Modifier.size(17.dp), tint = TextMuted); Spacer(Modifier.width(8.dp)); Column(Modifier.weight(1f)) { Text("Private channel", fontWeight = FontWeight.Bold, fontSize = 13.sp); Text(if (value) "Only you and the people you add can view or join." else "Anyone in $spaceName can view or join this channel.", color = TextMuted, fontSize = 11.sp) }; Switch(value, null, Modifier.minimumInteractiveComponentSize(), colors = caperSwitchColors())
}

@Composable internal fun ConfirmDialog(
    title: String, body: String, action: String, busy: Boolean, close: () -> Unit,
    pendingLabel: String = if (action.startsWith("Delete")) "Deleting…" else "Saving…",
    /** The app-wide error, shown once this action has run. */
    error: String? = null,
    /** Cancel takes the initial focus, so Enter or a stray key press never confirms. */
    focusCancel: Boolean = false,
    confirm: () -> Unit,
) = CaperDialog(title, close, busy = busy) {
    var confirmed by remember { mutableStateOf(false) }
    val cancelFocus = remember { FocusRequester() }
    if (focusCancel) LaunchedEffect(Unit) { runCatching { cancelFocus.requestFocus() } }
    Text(body, color = TextMuted)
    error?.takeIf { confirmed }?.let { Text(it, color = ErrorText, fontSize = 12.sp) }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        // Web: Cancel waits for the action; the action shows its progress.
        TextButton(close, Modifier.focusRequester(cancelFocus), enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }; Spacer(Modifier.width(8.dp))
        Button({ confirmed = true; confirm() }, enabled = !busy, shape = MaterialTheme.shapes.small, colors = ButtonDefaults.buttonColors(containerColor = Danger)) {
            PendingLabel(action, pendingLabel, busy)
        }
    }
}

@Composable internal fun CaperDialog(
    title: String,
    close: () -> Unit,
    wide: Boolean = false,
    description: String? = null,
    footer: (@Composable () -> Unit)? = null,
    titleIcon: Int? = null,
    /** Drawn above the title, like What's new's Caper face. */
    heroIcon: Int? = null,
    /** Right under the title, e.g. What's new's linked version. */
    subtitle: (@Composable () -> Unit)? = null,
    /** A request is in flight: X, back and outside taps wait, so it can't finish behind a closed dialog. */
    busy: Boolean = false,
    /** False when the dialog's own Done already closes it (back and outside taps still do). */
    showClose: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) {
    Dialog({ if (!busy) close() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        BoxWithConstraints(Modifier.swipeCancelsPresses().padding(16.dp).widthIn(max = if (wide) 600.dp else 460.dp).fillMaxWidth(), contentAlignment = Alignment.Center) {
            // Short dialogs fit their content; long ones scroll below a fixed heading (web).
            // Named by its title, like web's aria-labelledby.
            Surface(Modifier.fillMaxWidth().heightIn(max = minOf(maxHeight, 760.dp)).semantics { paneTitle = title }, color = Surface, shape = DialogShape, border = BorderStroke(1.dp, Border)) {
                Column {
                    Row(Modifier.fillMaxWidth().padding(start = 22.dp, end = if (showClose) 10.dp else 22.dp, top = if (showClose || heroIcon == null) 10.dp else 22.dp, bottom = if (description != null || subtitle != null) 16.dp else 10.dp), verticalAlignment = Alignment.Top) {
                        Column(Modifier.weight(1f)) {
                            // Centered on the close button's row; the title follows below.
                            heroIcon?.let { Image(painterResource(it), contentDescription = null, modifier = Modifier.padding(top = 6.dp, bottom = 10.dp).size(36.dp)) }
                            // As tall as the close button, so the X stays level with the title.
                            Row(Modifier.heightIn(min = if (heroIcon != null) 0.dp else 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                titleIcon?.let { Image(painterResource(it), contentDescription = null, modifier = Modifier.size(32.dp)) }
                                Text(title, Modifier.semantics { heading() }, fontSize = 19.sp, fontWeight = FontWeight.Bold)
                            }
                            description?.let { Text(it, color = TextMuted, fontSize = 12.sp, lineHeight = 17.sp) }
                            subtitle?.let { Box(Modifier.padding(top = 2.dp)) { it() } }
                        }
                        if (showClose) {
                            Spacer(Modifier.width(8.dp))
                            val interactions = remember { MutableInteractionSource() }
                            IconButton(close, Modifier.size(48.dp), enabled = !busy, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), "Close $title", Modifier.iconMotion(IconMotion.Close, interactions), tint = if (busy) TextMuted.copy(alpha = 0.4f) else TextMuted) }
                        }
                    }
                    HorizontalDivider(color = Border)
                    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(22.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                        content()
                    }
                    if (footer != null) { HorizontalDivider(color = Border); footer() }
                }
            }
        }
    }
}

/**
 * A button's [label], or [pendingLabel] while its request runs, sized for the wider of the two so
 * the button never resizes (and its neighbours never shift) as the label changes (web).
 */
@Composable internal fun PendingLabel(label: String, pendingLabel: String, pending: Boolean) = Box(contentAlignment = Alignment.Center) {
    Text(if (pending) label else pendingLabel, Modifier.alpha(0f).clearAndSetSemantics {})
    Text(if (pending) pendingLabel else label)
}

/** [pendingLabel] says what the request is doing; [canSubmit] is false while the required field is empty. */
@Composable private fun DialogActions(
    close: () -> Unit, label: String, busy: Boolean, pendingLabel: String = "Saving…", canSubmit: Boolean = true, action: () -> Unit,
) = Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
    TextButton(close, enabled = !busy, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }; Spacer(Modifier.width(8.dp))
    Button(action, enabled = !busy && canSubmit, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel(label, pendingLabel, busy) }
}

private val UsernameRegex = Regex("^[a-z0-9_]{3,32}$")
private fun normalizeUsername(value: String) = value.lowercase().filter { it in 'a'..'z' || it in '0'..'9' || it == '_' }.take(32)
internal fun usernameValid(username: String) = UsernameRegex.matches(username)

/** Web's MemberManager checks before inviting [username] to a space or, with [channel], a private channel. */
internal fun memberInviteError(username: String, members: List<Member>, invitations: List<Member>, channel: Boolean): String? = when {
    !usernameValid(username) -> "Use 3–32 lowercase letters, numbers, or underscores."
    members.any { it.username == username } -> if (channel) "This person already has access to this channel." else "This person is already in the space."
    invitations.any { it.username == username } -> "This person already has a pending invitation."
    else -> null
}

/** Web's copy for the server's member errors. */
internal fun memberAddError(message: String): String = when (message) {
    "user not found" -> "User not found. Check the username and try again."
    "user already in space" -> "This person is already in the space."
    "user already in channel" -> "This person already has access to this channel."
    "user already invited" -> "This person already has a pending invitation."
    "invalid username" -> "Use 3–32 lowercase letters, numbers, or underscores."
    else -> message
}
/** Web's displayNameError: [saved], the account's current name, stays savable unchanged even if it predates the invisible-character rule. */
internal fun displayNameError(displayName: String, saved: String?): String? =
    displayName.trim().takeIf { it != saved?.trim() && hasHiddenNameCharacters(it) }
        ?.let { "Display names cannot contain invisible or text-direction characters." }
internal fun profileValid(username: String, displayName: String, saved: String? = null) =
    usernameValid(username) && displayName.isNotBlank() &&
        displayName.codePointCount(0, displayName.length) <= 64 && displayName.none { it.isISOControl() } &&
        displayNameError(displayName, saved) == null
private fun String.codePointTake(max: Int): String = if (codePointCount(0, length) <= max) this else substring(0, offsetByCodePoints(0, max))
private fun localDate(value: String, zoneId: ZoneId): LocalDate? =
    chat.caper.android.data.parseTimestampInstant(value)?.atZone(zoneId)?.toLocalDate()
internal fun sameLocalDay(first: String, second: String, zoneId: ZoneId = ZoneId.systemDefault()): Boolean =
    localDate(first, zoneId)?.let { it == localDate(second, zoneId) } == true
internal fun fullDateLabel(
    value: String, zoneId: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault(),
    order: DateOrder = DateFormatStore.order,
): String = chat.caper.android.data.parseTimestampInstant(value)?.let { fullDate(it.atZone(zoneId), order, locale) }.orEmpty()
// Message times follow the chosen time format (`TimeFormatStore`, Automatic = the system's 12/24-hour setting); AM/PM uses the current locale.
/**
 * A header's time: "1:43 PM" today, "Yesterday at 1:43 PM", then "11/28/26, 1:43 PM",
 * so a row still says its day once its divider scrolls away. Calendar days, not elapsed hours.
 */
internal fun timeLabel(
    value: String,
    hour24: Boolean,
    today: LocalDate = LocalDate.now(),
    zoneId: ZoneId = ZoneId.systemDefault(),
    locale: Locale = Locale.getDefault(),
    order: DateOrder = DateFormatStore.order,
): String {
    val at = chat.caper.android.data.parseTimestampInstant(value)?.atZone(zoneId) ?: return ""
    val clock = clockTime(at, hour24, locale)
    return when (ChronoUnit.DAYS.between(at.toLocalDate(), today)) {
        in Long.MIN_VALUE..0L -> clock
        1L -> "Yesterday at $clock"
        else -> "${numericDate(at, order, locale)}, $clock"
    }
}
/** A grouped row's hover time, without AM/PM ("8:28"; "20:28" in 24-hour time). */
private fun shortTimeLabel(value: String, hour24: Boolean): String =
    chat.caper.android.data.parseTimestampInstant(value)?.let { shortClockTime(it.atZone(ZoneId.systemDefault()), hour24) }.orEmpty()

@Composable
private fun DirectUnreadBadge(count: Long?) {
    if (count != null && count > 0) {
        Text(if (count > 99) "99+" else count.toString(),
            Modifier.background(Terracotta, CircleShape).padding(horizontal = 6.dp, vertical = 2.dp)
                .clearAndSetSemantics { contentDescription = "$count unread messages" },
            color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold, maxLines = 1)
    } else {
        Box(Modifier.size(8.dp).background(TerracottaBright, CircleShape).semantics { contentDescription = "Unread" })
    }
}

/** What replaces the composer without Send messages. The app-review account, which only reads spaces it doesn’t own, is told why. */
private fun sendDenied(account: Account?) =
    if (account?.reviewAccount == true) {
        "We got complaints from a few people, so this review account can only read spaces it doesn’t own. Create your own space to test sending messages."
    } else {
        "You don’t have permission to send messages in this channel."
    }
