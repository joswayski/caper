package chat.caper.android

import androidx.compose.foundation.interaction.MutableInteractionSource
import android.app.DownloadManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.os.Build
import android.os.Environment
import androidx.annotation.OptIn
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.net.toUri
import androidx.core.content.FileProvider
import androidx.core.graphics.drawable.toBitmap
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import chat.caper.android.data.AttachmentPolicy
import chat.caper.android.data.withFreshUrls
import chat.caper.android.model.AppUiState
import chat.caper.android.model.AttachmentState
import chat.caper.android.model.ChatAttachment
import chat.caper.android.ui.*
import coil3.compose.AsyncImage
import coil3.asDrawable
import coil3.request.CachePolicy
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.size.Precision
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.CancellationException
import java.io.File
import java.util.UUID

/** Opens in the media viewer: a ready image or video with a URL. Other files keep their cards. */
internal fun ChatAttachment.viewable(): Boolean =
    (kind == "image" || kind == "video") && !unavailable && state == AttachmentState.READY && url != null

/** The files one viewer pages through (by attachment ID) and the page it opened on. */
internal data class ViewerPages(val ids: List<String>, val start: Int)

/**
 * What tapping [clicked] opens: that message's viewable images and videos in message order,
 * starting at [clicked]. Null when [clicked] is not viewable.
 */
internal fun viewerPages(attachments: List<ChatAttachment>, clicked: String, revealed: Set<String> = emptySet()): ViewerPages? {
    // Pager keys must be unique; a repeated ID (which the API never sends) keeps its first place.
    val ids = attachments.filter { it.viewable() && (!it.spoiler || it.id in revealed) }.map { it.id }.distinct()
    val start = ids.indexOf(clicked)
    return if (start < 0) null else ViewerPages(ids, start)
}

/** "2 / 5"; nothing for a single file. */
internal fun viewerCounter(page: Int, count: Int): String? = if (count > 1) "${page + 1} / $count" else null

/** The stored size, which is what downloading costs; " · " follows a caption before it. */
internal fun viewerSize(size: Long?, afterCaption: Boolean): String? =
    size?.takeIf { it > 0 }?.let { (if (afterCaption) " · " else "") + AttachmentPolicy.formatBytes(it) }

/** [width] × [height] scaled to fit the viewport (`ContentScale.Fit`); the viewport when the size is unknown. */
internal fun fittedSize(width: Float, height: Float, viewportWidth: Float, viewportHeight: Float): Pair<Float, Float> {
    if (width <= 0f || height <= 0f) return viewportWidth to viewportHeight
    val scale = minOf(viewportWidth / width, viewportHeight / height)
    return width * scale to height * scale
}

/** How far a zoomed image may move from centre along one axis: until its edge meets the screen's. */
internal fun panLimit(content: Float, viewport: Float, scale: Float): Float = maxOf(0f, (content * scale - viewport) / 2f)

/**
 * [panLimit] on both axes for an image fitted [inset] in from each edge of the viewport. It pans
 * against the whole viewport, so a zoomed image still covers the margin.
 */
internal fun zoomPanLimits(width: Float, height: Float, viewportWidth: Float, viewportHeight: Float, inset: Float, scale: Float): Pair<Float, Float> {
    val (fittedWidth, fittedHeight) = fittedSize(width, height, viewportWidth - inset * 2, viewportHeight - inset * 2)
    return panLimit(fittedWidth, viewportWidth, scale) to panLimit(fittedHeight, viewportHeight, scale)
}

/** A name DownloadManager can write: no path separators, reserved or control characters, or leading dots. */
internal fun downloadName(name: String): String =
    name.replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim().trimStart('.').ifEmpty { "file" }

/** A timeline's open viewer: the files it pages through and the caption under their names. */
internal data class OpenViewer(val pages: ViewerPages, val caption: String?, val hideSpoiler: (String) -> Unit, val forwardOwnerId: String? = null)

/**
 * Holds a timeline's media viewer above its LazyColumn. A viewer composed in its message row
 * would close, stopping its video, once the row scrolls out of composition, as it does when new
 * messages arrive and the timeline follows them.
 */
internal class MediaViewerHost { var open by mutableStateOf<OpenViewer?>(null) }

/** The timeline's viewer host; files outside a timeline (forwarded conversations) keep their own viewer. */
internal val LocalMediaViewerHost = staticCompositionLocalOf<MediaViewerHost?> { null }

/**
 * [ids]' files as the conversation has them now, in [ids] order and on their freshest URLs, from
 * any loaded or pinned message or the original it forwards. Files no longer loaded are left out.
 */
internal fun liveAttachments(state: AppUiState, ids: List<String>): List<ChatAttachment> {
    val wanted = ids.toSet()
    val found = HashMap<String, ChatAttachment>()
    (state.messages + state.pinnedMessages).forEach { message ->
        (message.content.attachments + message.forward?.message?.content?.attachments.orEmpty()).forEach {
            if (it.id in wanted) found.putIfAbsent(it.id, it)
        }
    }
    return ids.mapNotNull { id -> found[id]?.withFreshUrls(state.freshAttachmentUrls[id]) }
}

/** [host]'s viewer over its files as [state] has them now; it closes once none is loaded (another conversation opened). */
@Composable internal fun HostedMediaViewer(host: MediaViewerHost, state: AppUiState, onLoadFailed: (ChatAttachment, Int?) -> Unit) {
    val open = host.open ?: return
    if (open.forwardOwnerId != null && (state.messages + state.pinnedMessages).none {
        it.id == open.forwardOwnerId && it.deletedAt == null && it.forward?.message != null
    }) return SideEffect { host.open = null }
    val attachments = remember(state.messages, state.pinnedMessages, state.freshAttachmentUrls, open) { liveAttachments(state, open.pages.ids) }
    if (attachments.isEmpty()) return SideEffect { host.open = null }
    val uriHandler = LocalUriHandler.current
    key(open) {
        MediaViewer(open.pages, attachments, open.caption, close = { host.open = null }, open = { url -> runCatching { uriHandler.openUri(url) } }, onLoadFailed = onLoadFailed, hideSpoiler = open.hideSpoiler)
    }
}

private const val MAX_ZOOM = 4f
private const val DOUBLE_TAP_ZOOM = 2f

/**
 * Full-screen viewer for one message's images and videos: swipe, arrows or the keyboard move
 * between them; images zoom; a video plays with controls while its page is showing. Pages follow
 * [attachments] live, so a re-signed URL reloads and a file removed meanwhile says so.
 */
@Composable internal fun MediaViewer(
    pages: ViewerPages, attachments: List<ChatAttachment>, caption: String?, close: () -> Unit,
    open: (String) -> Unit, onLoadFailed: (ChatAttachment, Int?) -> Unit,
    hideSpoiler: (String) -> Unit,
    profilePicture: Boolean = false,
    showActionsInitially: Boolean = false,
    respectReducedMotion: Boolean = false,
) {
    val ids = pages.ids
    val names = remember { attachments.associate { it.id to it.name } }
    val pager = rememberPagerState(pages.start) { ids.size }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val density = LocalDensity.current
    var notice by remember { mutableStateOf<String?>(null) }
    val dismiss = remember(scope) { ViewerDismiss(scope) }
    val live = { page: Int -> attachments.firstOrNull { it.id == ids[page] }?.takeIf { it.viewable() } }
    val go: (Int) -> Unit = { page -> if (page in ids.indices) scope.launch { pager.animateScrollToPage(page) } }
    LaunchedEffect(notice) { if (notice != null) { delay(4000); notice = null } }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        // Swiping down past this (or flinging down) closes; the backdrop fades on the way.
        val dismissAt = with(density) { 120.dp.toPx() }
        val flingAt = with(density) { 1000.dp.toPx() }
        val page = pager.currentPage
        val current = live(page)
        val url = current?.url
        Column(
            // A swipe that pages or closes never presses the buttons it starts on.
            Modifier.fillMaxSize().swipeCancelsPresses()
                // Drawn, not composed, so the backdrop fades with the finger without recomposing the viewer.
                .drawBehind { drawRect(Blackout.copy(alpha = 0.92f * dismiss.backdrop(dismissAt))) }
                .semantics { paneTitle = if (current?.kind == "video") "Video viewer" else "Image viewer" }
                // Hardware keyboards: Left/Right move between files.
                .onKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown) false else when (event.key) {
                        Key.DirectionLeft -> { go(page - 1); true }
                        Key.DirectionRight -> { go(page + 1); true }
                        else -> false
                    }
                }
                .focusRequester(focus).focusable(),
        ) {
            Row(
                Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .padding(start = 16.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(names[ids[page]].orEmpty(), Modifier.semantics { heading() }, color = Text, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val size = viewerSize(current?.size, caption != null)
                    if (caption != null || size != null) Row {
                        // The caption truncates first so the size stays whole on narrow screens.
                        caption?.let { Text(it, Modifier.weight(1f, fill = false), color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                        size?.let { Text(it, color = TextMuted, fontSize = 11.sp, maxLines = 1, softWrap = false) }
                    }
                }
                viewerCounter(page, ids.size)?.let {
                    Text(it, Modifier.padding(horizontal = 8.dp).semantics { contentDescription = "File ${page + 1} of ${ids.size}"; liveRegion = LiveRegionMode.Polite },
                        color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                }
                var actionsOpen by remember(current?.id, url) { mutableStateOf(showActionsInitially) }
                Box {
                    val interactions = remember { MutableInteractionSource() }
                    IconButton({ actionsOpen = true }, Modifier.semantics { contentDescription = "More media actions" }, enabled = url != null, interactionSource = interactions) {
                        Icon(painterResource(R.drawable.lucide_ellipsis), null, Modifier.size(20.dp).iconMotion(IconMotion.More, interactions), tint = if (url != null) Text else TextMuted.copy(alpha = 0.4f))
                    }
                    DropdownMenu(actionsOpen, { actionsOpen = false }, containerColor = SurfaceRaised, shape = PopoverShape) {
                        if (profilePicture) DropdownMenuItem(
                            text = { Text("Copy image", color = Text) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_copy) },
                            onClick = {
                                actionsOpen = false
                                if (current != null) scope.launch {
                                    notice = "Copying image…"
                                    notice = if (copyViewerImage(context, current)) "Image copied." else "Couldn’t copy the image."
                                }
                            },
                        )
                        if (!profilePicture) DropdownMenuItem(
                            text = { Text("Download", color = Text) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_download) },
                            onClick = {
                                actionsOpen = false
                                if (current != null && url != null) notice = if (download(context, current, url)) "Downloading ${current.name}…" else "Couldn’t start the download."
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("Copy media link", color = Text) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_link) },
                            onClick = {
                                actionsOpen = false
                                if (url != null) notice = if (runCatching {
                                        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Media link", url))
                                    }.isSuccess) "Media link copied." else "Couldn’t copy the media link."
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("Open in browser", color = Text) },
                            leadingIcon = { MenuItemIcon(R.drawable.lucide_external_link) },
                            onClick = { actionsOpen = false; url?.let(open) },
                        )
                    }
                }
                val interactions = remember { MutableInteractionSource() }
                IconButton(close, Modifier.semantics { contentDescription = "Close viewer" }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), null, Modifier.iconMotion(IconMotion.Close, interactions), tint = Text) }
            }
            // Separate row keeps the labelled action readable on narrow phones.
            if (attachments.firstOrNull { it.id == ids[page] }?.spoiler == true) {
                HideSpoilerButton({ close(); hideSpoiler(ids[page]) }, Modifier.align(Alignment.End)
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)).padding(horizontal = 8.dp))
            }
            Box(
                Modifier.weight(1f).fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                    .onSizeChanged { dismiss.viewport = it.height.toFloat() }
                    .draggable(
                        rememberDraggableState { dismiss.drag(it) }, Orientation.Vertical, enabled = !dismiss.leaving,
                        // A finger that catches the file on its way back holds it there.
                        onDragStarted = { dismiss.stop() },
                        onDragStopped = { velocity -> dismiss.release(velocity, dismissAt, flingAt, close) },
                    ),
            ) {
                HorizontalPager(pager, Modifier.fillMaxSize().graphicsLayer { translationY = dismiss.offset }, pageSpacing = 16.dp,
                    userScrollEnabled = !dismiss.leaving, key = { ids[it] }) { index ->
                    val attachment = live(index)
                    val active = index == pager.settledPage
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        when {
                            attachment == null -> Text("File removed", color = TextMuted, fontSize = 14.sp)
                            attachment.kind == "image" -> ViewerImage(attachment, active, onLoadFailed, respectReducedMotion = profilePicture || respectReducedMotion)
                            else -> ViewerVideo(attachment, active, onLoadFailed)
                        }
                    }
                }
                if (page > 0) PageButton(R.drawable.lucide_chevron_left, "Previous file", Modifier.align(Alignment.CenterStart)) { go(page - 1) }
                if (page < ids.lastIndex) PageButton(R.drawable.lucide_chevron_right, "Next file", Modifier.align(Alignment.CenterEnd)) { go(page + 1) }
                notice?.let {
                    Text(it, Modifier.align(Alignment.BottomCenter).padding(16.dp).background(SurfaceRaised, PopoverShape)
                        .padding(horizontal = 12.dp, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = Text, fontSize = 13.sp)
                }
            }
        }
    }
}

/**
 * The viewer's swipe-down-to-close. A finger moves the file 1:1 (never above its place); a short
 * or flung-back release springs it home from the finger's speed without bouncing, and a long or
 * flung release carries it off the bottom at that speed while the backdrop fades, then closes.
 * A finger that lands meanwhile grabs it where it is. Animations follow the system's animator
 * duration scale, so with animations removed it closes at once.
 */
@Stable
private class ViewerDismiss(private val scope: CoroutineScope) {
    /** How far down the file is, in pixels. */
    var offset by mutableFloatStateOf(0f)
        private set
    /** Where a closing slide began, or null while the viewer stays. */
    private var leavingFrom by mutableStateOf<Float?>(null)
    val leaving get() = leavingFrom != null
    /** The file area's height: how far the file falls to leave. */
    var viewport = 0f
    private var motion: Job? = null

    fun stop() {
        motion?.cancel()
        motion = null
    }

    fun drag(delta: Float) {
        if (leaving) return
        stop()
        offset = (offset + delta).coerceAtLeast(0f)
    }

    fun release(velocity: Float, dismissAt: Float, flingAt: Float, close: () -> Unit) {
        if (leaving) return
        stop()
        val from = offset
        if (viewerDismisses(from, velocity, dismissAt, flingAt)) {
            val to = maxOf(viewport, from + 1f)
            leavingFrom = from
            val timing = releaseTiming(to - from, velocity, maxMillis = MOTION_SLOW)
            motion = scope.launch {
                animate(from, to, animationSpec = tween(timing.durationMillis, easing = CubicBezierEasing(0.2f, 0.2f * timing.slope, 0.35f, 1f))) { value, _ -> offset = value }
                close()
            }
        } else motion = scope.launch {
            animate(from, 0f, initialVelocity = velocity, animationSpec = spring(Spring.DampingRatioNoBouncy, Spring.StiffnessMediumLow)) { value, _ ->
                offset = value.coerceAtLeast(0f)
            }
        }
    }

    /** The backdrop's opacity: half gone by [dismissAt], then fading out as the file leaves. */
    fun backdrop(dismissAt: Float): Float {
        val from = leavingFrom
        val held = 1f - ((from ?: offset) / dismissAt).coerceIn(0f, 1f) / 2f
        if (from == null) return held
        val left = ((offset - from) / (viewport - from).coerceAtLeast(1f)).coerceIn(0f, 1f)
        return held * (1f - left)
    }
}

@Composable private fun PageButton(icon: Int, label: String, modifier: Modifier, onClick: () -> Unit) {
    IconButton(onClick, modifier.padding(horizontal = 8.dp).semantics { contentDescription = label },
        colors = IconButtonDefaults.iconButtonColors(containerColor = Blackout.copy(alpha = 0.72f), contentColor = Text)) {
        Icon(painterResource(icon), null, Modifier.size(20.dp))
    }
}

/**
 * The original over its preview (or a spinner) while it loads, at full resolution for zooming
 * (Coil caps decoded bitmaps at 4096 px a side). GIFs and animated WebP play. An original this
 * device cannot decode stays on the preview.
 */
@Composable private fun ViewerImage(attachment: ChatAttachment, active: Boolean, onLoadFailed: (ChatAttachment, Int?) -> Unit, respectReducedMotion: Boolean = false) {
    val url = attachment.url ?: return
    val context = LocalContext.current
    val preview = attachment.previewUrl
    var loaded by remember(url) { mutableStateOf<IntSize?>(null) }
    var failed by remember(url) { mutableStateOf(false) }
    val animate = !respectReducedMotion || !reducedMotion()
    val request = remember(url, attachment.id, animate) {
        AttachmentImages.request(context, url, "${attachment.id}:original").newBuilder()
            // At most 4096 px, never enlarged (exact sizing made a 1080 px photo 64 MiB), and
            // kept out of the memory cache, where one original pushed out the chat's thumbnails.
            .size(4096)
            .precision(Precision.INEXACT)
            .memoryCachePolicy(CachePolicy.READ_ONLY)
            .apply { if (respectReducedMotion) memoryCacheKey("${attachment.id}:original:$animate") }
            .apply { if (animate) decoderFactory(animatedDecoderFactory()) }
            .build()
    }
    val known = attachment.width?.let { width -> attachment.height?.let { IntSize(width, it) } }
    var animatable by remember(request) { mutableStateOf<android.graphics.drawable.Animatable?>(null) }
    PauseAnimatableWhenHidden(animatable, paused = !active)
    ZoomableImage(active, loaded ?: known, Modifier.clearAndSetSemantics { contentDescription = attachment.name }) {
        if (loaded == null) when {
            preview != null -> AttachmentImage(attachment, preview, "display", Modifier.fillMaxSize(), ContentScale.Fit, onLoadFailed)
            failed -> Text("This image could not be shown.", color = ErrorText, fontSize = 12.sp)
            else -> Spinner(null, Modifier.size(28.dp))
        }
        if (!failed || preview == null) AsyncImage(
            model = request, contentDescription = attachment.name, imageLoader = AttachmentImages.loader(context),
            modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Fit,
            onSuccess = {
                animatable = if (animate) it.result.image.animatableOrNull(context.resources) else null
                loaded = IntSize(it.result.image.width, it.result.image.height)
            },
            onError = { error ->
                animatable = null
                failed = true
                onLoadFailed(attachment, error.result.throwable.httpStatus())
            },
        )
    }
}

/**
 * Fits [content] to the area, [inset] in from its edges, and zooms it: pinch, or double-tap to
 * toggle 2× on the tapped point; one finger pans while zoomed, until the image's edges meet the
 * area's. Unzoomed one-finger drags are left to the caller (the viewer's pager and swipe-to-close).
 * The media viewer and a staged file's preview share it.
 */
@Composable internal fun ZoomableImage(
    active: Boolean,
    contentSize: IntSize?,
    modifier: Modifier,
    inset: Dp = 0.dp,
    onTapOutside: (() -> Unit)? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    var viewport by remember { mutableStateOf(IntSize.Zero) }
    val bounds by rememberUpdatedState(contentSize)
    val margin by rememberUpdatedState(with(LocalDensity.current) { inset.toPx() })
    val outside by rememberUpdatedState(onTapOutside)
    val scope = rememberCoroutineScope()
    // A double tap's zoom, which a pinch or pan takes over from where it is.
    val zoomMotion = remember { object { var job: Job? = null } }
    // Moving to another file resets the zoom.
    LaunchedEffect(active) { if (!active) { zoomMotion.job?.cancel(); scale = 1f; offset = Offset.Zero } }
    fun clamped(value: Offset, zoom: Float): Offset {
        val (x, y) = zoomPanLimits(
            bounds?.width?.toFloat() ?: 0f, bounds?.height?.toFloat() ?: 0f, viewport.width.toFloat(), viewport.height.toFloat(), margin, zoom,
        )
        return Offset(value.x.coerceIn(-x, x), value.y.coerceIn(-y, y))
    }
    Box(
        modifier.fillMaxSize().onSizeChanged { viewport = it }
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { tap ->
                        val dismiss = outside ?: return@detectTapGestures
                        if (scale > 1f) return@detectTapGestures
                        val b = bounds
                        if (b == null || b.width <= 0 || b.height <= 0) {
                            dismiss()
                            return@detectTapGestures
                        }
                        val availW = (viewport.width - margin * 2f).coerceAtLeast(1f)
                        val availH = (viewport.height - margin * 2f).coerceAtLeast(1f)
                        val fit = minOf(availW / b.width, availH / b.height)
                        val drawnW = b.width * fit
                        val drawnH = b.height * fit
                        val left = (viewport.width - drawnW) / 2f
                        val top = (viewport.height - drawnH) / 2f
                        if (tap.x < left || tap.x > left + drawnW || tap.y < top || tap.y > top + drawnH) dismiss()
                    },
                    onDoubleTap = { tap ->
                    val center = Offset(size.width / 2f, size.height / 2f)
                    val toScale = if (scale > 1f) 1f else DOUBLE_TAP_ZOOM
                    val toOffset = if (toScale == 1f) Offset.Zero else clamped((center - tap) * (DOUBLE_TAP_ZOOM - 1f), DOUBLE_TAP_ZOOM)
                    val fromScale = scale
                    val fromOffset = offset
                    zoomMotion.job?.cancel()
                    // Zooms about the tapped point, rather than jumping there.
                    zoomMotion.job = scope.launch {
                        animate(0f, 1f, animationSpec = tween(MOTION_BASE, easing = EaseOut)) { t, _ ->
                            scale = fromScale + (toScale - fromScale) * t
                            offset = fromOffset + (toOffset - fromOffset) * t
                        }
                    }
                })
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.count { it.pressed } > 1 || scale > 1f) {
                            zoomMotion.job?.cancel()
                            val center = Offset(size.width / 2f, size.height / 2f)
                            val centroid = event.calculateCentroid()
                            val next = (scale * event.calculateZoom()).coerceIn(1f, MAX_ZOOM)
                            // Zoom about the fingers: the point under them stays under them.
                            val moved = if (centroid.isSpecified) (centroid - center) * (1f - next / scale) + offset * (next / scale) else offset
                            offset = if (next == 1f) Offset.Zero else clamped(moved + event.calculatePan(), next)
                            scale = next
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                }
            }
            .graphicsLayer { scaleX = scale; scaleY = scale; translationX = offset.x; translationY = offset.y }
            .padding(inset),
        contentAlignment = Alignment.Center,
        content = content,
    )
}

/** [rememberAttachmentPlayback]'s player and what it has shown so far. */
internal class AttachmentPlayback(val player: ExoPlayer) {
    var rendered by mutableStateOf(false)
    var failed by mutableStateOf(false)
}

/**
 * An ExoPlayer for [attachment], prepared and released with the composition. Sound takes audio
 * focus unless [silent] (a stored GIF, which leaves other apps' audio alone). A re-signed URL
 * doesn't restart playback: the player keeps reading its URL until that fails, then carries on
 * from the same spot on the newest one; a failure with nothing newer goes to [onLoadFailed].
 */
@OptIn(UnstableApi::class)
@Composable internal fun rememberAttachmentPlayback(
    attachment: ChatAttachment, url: String, silent: Boolean, onLoadFailed: (ChatAttachment, Int?) -> Unit, configure: ExoPlayer.() -> Unit = {},
): AttachmentPlayback {
    val context = LocalContext.current
    val latest by rememberUpdatedState(attachment)
    val reportFailure by rememberUpdatedState(onLoadFailed)
    // The URL the player is reading.
    var source by remember(attachment.id) { mutableStateOf(url) }
    // A stored GIF loops, so it reads through the looping cache, shared with its inline tile.
    fun media(uri: String) = if (attachment.animated) LoopingVideoCache.item(uri, "attachment:${attachment.id}") else MediaItem.fromUri(uri)
    val playback = remember(attachment.id) {
        val player = if (attachment.animated) LoopingVideoCache.player(context) else ExoPlayer.Builder(context.applicationContext).build()
        AttachmentPlayback(player.apply {
            setAudioAttributes(AudioAttributes.DEFAULT, !silent)
            configure()
            setMediaItem(media(url))
        })
    }
    val player = playback.player
    fun reload(next: String) {
        source = next
        playback.failed = false
        player.setMediaItem(media(next), player.currentPosition)
        player.prepare()
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onRenderedFirstFrame() { playback.rendered = true }
            override fun onPlayerError(error: PlaybackException) {
                val fresh = latest.url
                if (fresh != null && fresh != source) reload(fresh)
                else {
                    playback.failed = true
                    reportFailure(latest, (error.cause as? HttpDataSource.InvalidResponseCodeException)?.responseCode)
                }
            }
        }
        player.addListener(listener)
        player.prepare()
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    // The fresh URL a failure asked for.
    LaunchedEffect(url) { if (playback.failed && url != source) reload(url) }
    return playback
}

/**
 * Plays while its page is the settled one and the app is visible, and pauses when paged away;
 * leaving the viewer releases it. A stored GIF loops silently without controls. The poster shows
 * until the first frame.
 */
@OptIn(UnstableApi::class)
@Composable private fun ViewerVideo(attachment: ChatAttachment, active: Boolean, onLoadFailed: (ChatAttachment, Int?) -> Unit) {
    val url = attachment.url ?: return
    val playback = rememberAttachmentPlayback(attachment, url, silent = attachment.animated, onLoadFailed) {
        if (attachment.animated) {
            volume = 0f
            repeatMode = Player.REPEAT_MODE_ONE
        }
    }
    val player = playback.player
    LifecycleStartEffect(player, active) {
        player.playWhenReady = active
        onStopOrDispose { player.pause() }
    }
    AndroidView(
        factory = {
            PlayerView(it).apply {
                useController = !attachment.animated
                setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING)
                setShutterBackgroundColor(android.graphics.Color.TRANSPARENT)
            }
        },
        update = { it.player = player },
        onRelease = { it.player = null },
        modifier = Modifier.fillMaxSize(),
    )
    if (!playback.rendered) attachment.previewUrl?.let { AttachmentImage(attachment, it, "display", Modifier.fillMaxSize(), ContentScale.Fit, onLoadFailed) }
    if (playback.failed) Text("This file could not be played.", color = ErrorText, fontSize = 12.sp)
}

/** Copy actual image pixels (a still PNG), never a signed URL masquerading as an image. */
private suspend fun copyViewerImage(context: Context, attachment: ChatAttachment): Boolean = try {
    val uri = withContext(Dispatchers.IO) {
        val request = AttachmentImages.request(context, attachment.url, "${attachment.id}:clipboard").newBuilder()
            .size(2048).allowHardware(false).build()
        val result = AttachmentImages.loader(context).execute(request) as? SuccessResult
            ?: return@withContext null
        val directory = File(context.cacheDir, "profile-media").apply { mkdirs() }
        directory.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - 86_400_000L }?.forEach { it.delete() }
        val file = File(directory, "${UUID.randomUUID()}.png")
        file.outputStream().use { check(result.image.asDrawable(context.resources).toBitmap().compress(Bitmap.CompressFormat.PNG, 100, it)) }
        FileProvider.getUriForFile(context, "${context.packageName}.notification-media", file)
    }
    if (uri == null) false else {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newUri(context.contentResolver, "Profile picture", uri))
        true
    }
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (_: Exception) {
    false
}

/**
 * Saves the file with the system download manager, which shows progress and opens it from its
 * notification. Android 10+ writes to the shared Downloads folder without a permission; older
 * versions would need storage access for that, so they keep it in the app's own Downloads folder.
 */
private fun download(context: Context, attachment: ChatAttachment, url: String): Boolean = runCatching {
    val name = downloadName(attachment.name)
    val request = DownloadManager.Request(url.toUri())
        .setTitle(attachment.name)
        .setMimeType(attachment.contentType)
        .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) request.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
    else request.setDestinationInExternalFilesDir(context, Environment.DIRECTORY_DOWNLOADS, name)
    context.getSystemService(DownloadManager::class.java).enqueue(request)
}.isSuccess
