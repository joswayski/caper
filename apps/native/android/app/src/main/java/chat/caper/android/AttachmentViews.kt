package chat.caper.android

import androidx.compose.ui.platform.LocalConfiguration
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.os.Build
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeOut
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.graphics.drawable.toBitmap
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import java.io.File
import chat.caper.android.data.AttachmentEdit
import chat.caper.android.data.AttachmentPolicy
import chat.caper.android.data.VoiceMessages
import chat.caper.android.data.isVoiceMessage
import chat.caper.android.model.AttachmentState
import chat.caper.android.model.ChatAttachment
import chat.caper.android.model.ChatEmbed
import chat.caper.android.model.EmbedBlock
import chat.caper.android.model.MessageReply
import chat.caper.android.model.DraftAttachmentUi
import chat.caper.android.ui.*
import coil3.ImageLoader
import coil3.asDrawable
import coil3.asImage
import coil3.compose.AsyncImage
import coil3.disk.DiskCache
import coil3.gif.AnimatedImageDecoder
import coil3.gif.GifDecoder
import coil3.memory.MemoryCache
import coil3.network.HttpException
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.ImageRequest
import coil3.serviceLoaderEnabled
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import okio.Path.Companion.toOkioPath

/**
 * One image loader for attachments. Caches are keyed by attachment ID, so re-signed URLs reuse
 * them. OkHttp adds `Accept-Encoding: gzip` itself, so a gzip-encoded response is decoded
 * transparently. Below API 31 the platform cannot decode AVIF, so a bundled decoder handles it.
 * Animation decoders are selected per request so posters and reduced-motion images stay still.
 */
internal object AttachmentImages {
    @Volatile private var loader: ImageLoader? = null

    fun loader(context: Context): ImageLoader = loader ?: synchronized(this) {
        loader ?: context.applicationContext.let { app ->
            ImageLoader.Builder(app)
                .serviceLoaderEnabled(false)
                .components {
                    // Delivery URLs are already signed; never follow redirects or attach credentials.
                    add(OkHttpNetworkFetcherFactory(callFactory = { chat.caper.android.data.SharedHttpClient.base.newBuilder().followRedirects(false).followSslRedirects(false).build() }))
                    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) add(AvifCompatDecoder.Factory())
                }
                .memoryCache { MemoryCache.Builder().maxSizePercent(app, 0.15).build() }
                .diskCache { DiskCache.Builder().directory(app.cacheDir.resolve("attachment-images").toOkioPath()).maxSizeBytes(128L * 1024 * 1024).build() }
                .build()
                .also { loader = it }
        }
    }

    fun request(context: Context, data: Any?, key: String): ImageRequest =
        ImageRequest.Builder(context).data(data).memoryCacheKey(key).diskCacheKey(key).build()

    fun trimMemory(@Suppress("UNUSED_PARAMETER") context: Context) {
        loader?.memoryCache?.clear()
    }
}

internal fun Throwable.httpStatus(): Int? = (this as? HttpException)?.response?.code

/**
 * Reserved display size before the image loads (web `frame`: at most 360 × 300,
 * or 280 × 220 on a phone, where a photo stays a preview rather than half the screen).
 */
internal fun attachmentFrame(width: Int?, height: Int?, compact: Boolean = false): Pair<Int, Int>? {
    val maxWidth = if (compact) 280 else 360
    val maxHeight = if (compact) 220 else 300
    if (width == null || height == null || width <= 0 || height <= 0) return null
    val scale = minOf(1.0, maxWidth.toDouble() / width, maxHeight.toDouble() / height)
    return maxOf(1, Math.round(width * scale).toInt()) to maxOf(1, Math.round(height * scale).toInt())
}

/** A phone-width window (web's 760px layout): photos and galleries show smaller. */
@Composable private fun compactMedia(): Boolean = LocalConfiguration.current.screenWidthDp <= 760

internal fun durationLabel(durationMs: Long?): String? {
    val seconds = (durationMs ?: return null) / 1000
    return if (seconds >= 3600) "%d:%02d:%02d".format(java.util.Locale.US, seconds / 3600, seconds / 60 % 60, seconds % 60) else "%d:%02d".format(java.util.Locale.US, seconds / 60, seconds % 60)
}

/**
 * Files under a message, shown by processing status. Pending rows show local copies and are not
 * interactive. [progress] is the latest server percent per file; [localPreviews] are this
 * device's own picked images, shown while the server processes them. Tapping a ready image or
 * video opens the media viewer on this message's images and videos (the timeline's
 * [LocalMediaViewerHost] when there is one); [caption] (sender and time) shows under the file
 * name there.
 */
@Composable internal fun MessageAttachments(
    attachments: List<ChatAttachment>,
    pending: Boolean,
    onLoadFailed: (ChatAttachment, Int?) -> Unit,
    progress: Map<String, Int> = emptyMap(),
    localPreviews: Map<String, String> = emptyMap(),
    caption: String? = null,
    forwardOwnerId: String? = null,
) {
    if (attachments.isEmpty()) return
    var viewer by remember { mutableStateOf<ViewerPages?>(null) }
    var playing by remember { mutableStateOf<String?>(null) }
    var revealed by remember(attachments.map { it.id to it.spoiler }) { mutableStateOf(emptySet<String>()) }
    val uriHandler = LocalUriHandler.current
    val still = reducedMotion()
    // The system browser downloads or shows the file and handles `Content-Encoding: gzip` itself.
    val open: (String) -> Unit = { url -> runCatching { uriHandler.openUri(url) } }
    val host = LocalMediaViewerHost.current
    val hide: (String) -> Unit = { id ->
        revealed = revealed - id
        if (playing == id) playing = null
        viewer = null
        host?.open = null
    }
    val view: (ChatAttachment) -> (() -> Unit)? = { attachment ->
        if (pending) null else ({
            val pages = viewerPages(attachments, attachment.id, revealed)
            if (host != null) host.open = pages?.let { OpenViewer(it, caption, hide, forwardOwnerId) } else viewer = pages
        })
    }
    @Composable fun AttachmentContent(attachment: ChatAttachment, modifier: Modifier, shape: Shape) {
        val url = attachment.url
        val visual = attachment.kind == "image" || attachment.kind == "video"
        val status = when {
            attachment.unavailable -> "File removed"
            attachment.state == AttachmentState.FAILED -> "Processing failed"
            attachment.state != AttachmentState.PROCESSING && url == null -> "File unavailable"
            else -> null
        }
        when {
            attachment.spoiler && attachment.id !in revealed -> Surface(
                modifier = modifier.then(if (modifier == Modifier) Modifier.fillMaxWidth().height(if (visual) 180.dp else 64.dp) else Modifier)
                    .clip(shape).clickable(role = Role.Button, onClickLabel = "Reveal spoiler attachment") {
                        revealed = revealed + attachment.id
                    },
                color = Surface, shape = shape, border = BorderStroke(1.dp, Border),
            ) {
                val source = if (visual && !attachment.unavailable && attachment.state != AttachmentState.FAILED) {
                    attachment.previewUrl ?: if (attachment.kind == "image") attachment.url else null
                } else null
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    SpoilerThumbnail(source, "${attachment.id}:spoiler") { onLoadFailed(attachment, it.httpStatus()) }
                    SpoilerBadge(revealHint = true)
                }
            }
            visual && status != null -> MediaFrame(attachment, null, description = "${attachment.name}, $status", modifier = modifier, shape = shape) {
                Column(Modifier.align(Alignment.Center).padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(attachment.name, color = TextMuted, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(status, color = if (attachment.state == AttachmentState.FAILED) ErrorText else TextMuted, fontSize = 11.sp)
                }
            }
            attachment.unavailable -> FileCard(attachment, null)
            attachment.state == AttachmentState.FAILED -> FileCard(attachment, null, detail = "Couldn’t process this file", error = true)
            attachment.state == AttachmentState.PROCESSING -> ProcessingAttachment(
                attachment, attachment.previewUrl ?: localPreviews[attachment.id], progress[attachment.id], onLoadFailed, modifier, shape,
            )
            url == null -> FileCard(attachment, null)
            attachment.kind == "image" -> MediaFrame(attachment, view(attachment), modifier = modifier, shape = shape) {
                val gif = attachment.contentType == "image/gif"
                AttachmentImage(
                    attachment, if (gif) url else attachment.previewUrl ?: url,
                    if (gif) "gif" else "display", Modifier.fillMaxSize(), ContentScale.Crop, onLoadFailed,
                    animate = gif && !still,
                )
            }
            // Stored GIFs and animated images: muted, looping, inline, no controls.
            attachment.kind == "video" && attachment.animated -> MediaFrame(attachment, view(attachment), modifier = modifier, shape = shape) {
                AttachmentImage(attachment, attachment.previewUrl, "display", Modifier.fillMaxSize(), ContentScale.Crop, onLoadFailed)
                if (!pending && !still) AnimatedVideo(attachment, url, onLoadFailed)
            }
            attachment.kind == "video" -> MediaFrame(attachment, view(attachment), modifier = modifier, shape = shape) {
                AttachmentImage(attachment, attachment.previewUrl, "display", Modifier.fillMaxSize(), ContentScale.Crop, onLoadFailed)
                Surface(Modifier.align(Alignment.Center).size(44.dp), shape = CircleShape, color = Blackout.copy(alpha = 0.72f)) {
                    Icon(painterResource(R.drawable.lucide_play), null, Modifier.padding(12.dp), tint = Text)
                }
                durationLabel(attachment.durationMs)?.let {
                    Text(it, Modifier.align(Alignment.BottomEnd).padding(6.dp).background(Blackout.copy(alpha = 0.72f), SmallShape).padding(horizontal = 5.dp, vertical = 2.dp), color = Text, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                }
            }
            attachment.isVoiceMessage -> VoiceMessage(attachment, pending, onLoadFailed, modifier)
            attachment.kind == "audio" -> FileCard(attachment, if (pending) null else ({ playing = attachment.id }), R.drawable.lucide_play)
            else -> FileCard(attachment, if (pending) null else ({ open(url) }))
        }
    }
    @Composable fun RenderAttachment(attachment: ChatAttachment, modifier: Modifier, shape: Shape) {
        if (!attachment.spoiler || attachment.id !in revealed) {
            AttachmentContent(attachment, modifier, shape)
        } else if (attachment.kind == "image" || attachment.kind == "video") {
            Box(modifier) {
                AttachmentContent(attachment, if (modifier == Modifier) Modifier else Modifier.fillMaxSize(), shape)
                HideSpoilerButton({ hide(attachment.id) }, Modifier.align(Alignment.TopEnd).padding(4.dp))
            }
        } else {
            Column(modifier) {
                HideSpoilerButton({ hide(attachment.id) }, Modifier.align(Alignment.End))
                AttachmentContent(attachment, Modifier, shape)
            }
        }
    }
    val (visuals, others) = attachments.partition { it.kind == "image" || it.kind == "video" }
    // Voice messages take their own row (up to the player's width) above other files.
    val (voices, files) = others.partition { it.isVoiceMessage }
    Column(Modifier.padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        voices.forEach { attachment -> key(attachment.id) { RenderAttachment(attachment, Modifier, CardShape) } }
        if (visuals.size == 1) RenderAttachment(visuals.single(), Modifier, ItemShape)
        else if (visuals.isNotEmpty()) BoxWithConstraints(Modifier.widthIn(max = if (compactMedia()) 300.dp else 480.dp).fillMaxWidth()) {
            val cells = attachmentGalleryCells(visuals.size, maxWidth.value)
            val height = cells.maxOf { it.y + it.height }
            Box(Modifier.fillMaxWidth().height(height.dp)) {
                visuals.forEachIndexed { index, attachment -> key(attachment.id) {
                    val cell = cells[index]
                    val shape = RoundedCornerShape(
                        topStart = if (cell.left && cell.top) RadiusItem else 1.dp,
                        topEnd = if (cell.right && cell.top) RadiusItem else 1.dp,
                        bottomEnd = if (cell.right && cell.bottom) RadiusItem else 1.dp,
                        bottomStart = if (cell.left && cell.bottom) RadiusItem else 1.dp,
                    )
                    RenderAttachment(attachment, Modifier.offset(cell.x.dp, cell.y.dp).size(cell.width.dp, cell.height.dp), shape)
                } }
            }
        }
        if (files.isNotEmpty()) BoxWithConstraints(Modifier.widthIn(max = 480.dp).fillMaxWidth()) {
            // Keep two readable cards only when each has at least 220 dp of room.
            val columns = if (maxWidth >= 446.dp) 2 else 1
            val cardWidth = (maxWidth - 6.dp * (columns - 1)) / columns
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                files.chunked(columns).forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        row.forEach { attachment -> key(attachment.id) {
                            Box(Modifier.width(cardWidth)) { RenderAttachment(attachment, Modifier, CardShape) }
                        } }
                    }
                }
            }
        }
    }
    viewer?.let { MediaViewer(it, attachments, caption, close = { viewer = null }, open = open, onLoadFailed = onLoadFailed, hideSpoiler = hide) }
    attachments.firstOrNull { it.id == playing && it.url != null && it.state == AttachmentState.READY }?.let { attachment ->
        MediaPlayerDialog(attachment, close = { playing = null }, open = open, onLoadFailed = onLoadFailed)
    }
}

/** Placeholder while the media worker compresses the file: preview (if any), spinner and percent. */
@Composable private fun ProcessingAttachment(attachment: ChatAttachment, preview: String?, percent: Int?, onLoadFailed: (ChatAttachment, Int?) -> Unit, modifier: Modifier = Modifier, shape: Shape = ItemShape) {
    val label = if (percent != null) "Processing… $percent%" else "Processing…"
    val visual = attachment.kind == "image" || attachment.kind == "video"
    if (!visual) {
        FileCard(attachment, null, detail = label, busy = percent ?: -1)
        return
    }
    MediaFrame(attachment, null, description = "${attachment.name}, $label", modifier = modifier, shape = shape) {
        AttachmentImage(attachment, preview, "processing", Modifier.fillMaxSize(), ContentScale.Crop, onLoadFailed)
        Box(Modifier.fillMaxSize().background(Blackout.copy(alpha = if (preview != null) 0.45f else 0f)))
        Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Spinner(percent, Modifier.size(28.dp))
            Text(label, color = Text, fontSize = 11.sp, fontWeight = FontWeight.Bold)
        }
    }
}

@Composable internal fun Spinner(percent: Int?, modifier: Modifier) {
    if (percent != null && percent > 0) CircularProgressIndicator(
        progress = { percent / 100f }, modifier = modifier, color = Terracotta, trackColor = Border, strokeWidth = 3.dp,
    ) else CircularProgressIndicator(modifier = modifier, color = Terracotta, trackColor = Border, strokeWidth = 3.dp)
}

/**
 * Looping videos (stored GIFs, GIF embeds) read through one disk cache: ExoPlayer opens a
 * progressive file again for every repeat, so without it each loop downloaded the whole clip
 * and the radio never rested while one showed. Keyed by attachment, so a re-signed URL reuses it.
 */
@OptIn(UnstableApi::class)
internal object LoopingVideoCache {
    @Volatile private var cache: SimpleCache? = null

    /** A player whose media loads through the cache. */
    fun player(context: Context): ExoPlayer {
        val app = context.applicationContext
        val cache = cache ?: synchronized(this) {
            cache ?: SimpleCache(File(app.cacheDir, "looping-videos"), LeastRecentlyUsedCacheEvictor(64L * 1024 * 1024),
                StandaloneDatabaseProvider(app)).also { cache = it }
        }
        val source = CacheDataSource.Factory().setCache(cache).setUpstreamDataSourceFactory(DefaultDataSource.Factory(app))
            .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)
        return ExoPlayer.Builder(app).setMediaSourceFactory(DefaultMediaSourceFactory(app).setDataSourceFactory(source)).build()
    }

    /** [url], cached under [key]. */
    fun item(url: String, key: String): MediaItem = MediaItem.Builder().setUri(url).setCustomCacheKey(key).build()
}

/** Caps simultaneous inline looping ExoPlayer instances so scrolling GIFs cannot exhaust hardware decoders. */
internal object InlineLoopingVideoSlots {
    private const val MAX_SLOTS = 3
    private val active = mutableStateListOf<String>()

    fun acquire(key: String) {
        if (key !in active) active.add(key)
    }

    fun release(key: String) {
        active.remove(key)
    }

    /** True when [key] holds one of the [MAX_SLOTS] most recently acquired slots. */
    fun allowed(key: String): Boolean {
        val index = active.indexOf(key)
        return index >= 0 && index >= active.size - MAX_SLOTS
    }
}

/** A stored GIF: plays muted and looping like the original, with no controls. */
@OptIn(UnstableApi::class)
@Composable private fun BoxScope.AnimatedVideo(attachment: ChatAttachment, url: String, onLoadFailed: (ChatAttachment, Int?) -> Unit) {
    val slotKey = "att:${attachment.id}"
    DisposableEffect(slotKey) {
        InlineLoopingVideoSlots.acquire(slotKey)
        onDispose { InlineLoopingVideoSlots.release(slotKey) }
    }
    if (!InlineLoopingVideoSlots.allowed(slotKey)) return
    val context = LocalContext.current
    val latest by rememberUpdatedState(attachment)
    val reportFailure by rememberUpdatedState(onLoadFailed)
    var failed by remember(url) { mutableStateOf(false) }
    val player = remember(url) {
        LoopingVideoCache.player(context).apply {
            volume = 0f
            repeatMode = Player.REPEAT_MODE_ONE
            setMediaItem(LoopingVideoCache.item(url, "attachment:${attachment.id}"))
            addListener(object : Player.Listener {
                override fun onPlayerError(error: PlaybackException) {
                    failed = true
                    reportFailure(latest, (error.cause as? HttpDataSource.InvalidResponseCodeException)?.responseCode)
                }
            })
            prepare()
        }
    }
    DisposableEffect(player) { onDispose { player.release() } }
    // Like the viewer's video: plays only while the app is visible and not covered by Settings.
    val covered = LocalSpaceGlowPaused.current
    LifecycleStartEffect(player, covered) {
        if (covered) player.pause() else player.playWhenReady = true
        onStopOrDispose { player.pause() }
    }
    if (failed) return
    AndroidView(
        factory = {
            PlayerView(it).apply {
                useController = false
                setShutterBackgroundColor(android.graphics.Color.TRANSPARENT)
                resizeMode = androidx.media3.ui.AspectRatioFrameLayout.RESIZE_MODE_ZOOM
            }
        },
        update = { it.player = player },
        onRelease = { it.player = null },
        modifier = Modifier.matchParentSize(),
    )
}

@Composable private fun MediaFrame(
    attachment: ChatAttachment, onClick: (() -> Unit)?, description: String = attachment.name,
    modifier: Modifier = Modifier, shape: Shape = ItemShape, content: @Composable BoxScope.() -> Unit,
) {
    val frame = attachmentFrame(attachment.width, attachment.height, compactMedia())
    val width: Dp = (frame?.first ?: 240).dp
    val ratio = frame?.let { it.first.toFloat() / it.second } ?: (4f / 3f)
    Box(
        modifier.then(if (modifier == Modifier) Modifier.widthIn(max = width).fillMaxWidth().aspectRatio(ratio) else Modifier)
            .clip(shape).background(Surface).border(1.dp, Border, shape)
            .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClickLabel = "Open ${attachment.name}", onClick = onClick) else Modifier)
            .semantics { contentDescription = description },
        content = content,
    )
}

/** Quote previews never load spoilers, unavailable files, or raw video streams as thumbnails. */
internal fun replyAttachmentPreviewUrl(attachment: ChatAttachment): String? = when {
    attachment.spoiler || attachment.unavailable || attachment.state != AttachmentState.READY -> null
    attachment.kind !in setOf("image", "video") -> null
    else -> attachment.previewUrl ?: attachment.url.takeIf { attachment.kind == "image" && !attachment.animated && attachment.contentType != "image/gif" }
}

private fun replyEmbedThumb(embed: ChatEmbed): String? {
    val images = embed.blocks.filterIsInstance<EmbedBlock.Images>()
    val firstImage = (images.firstOrNull { it.thumbnail } ?: images.firstOrNull())?.items?.firstOrNull()?.url
    if (firstImage != null) return firstImage
    val playerPoster = embed.blocks.filterIsInstance<EmbedBlock.Player>().firstOrNull()?.poster
    if (playerPoster != null) return playerPoster
    val videoPoster = embed.blocks.filterIsInstance<EmbedBlock.Video>().firstOrNull()?.poster
    if (videoPoster != null) return videoPoster
    return embed.blocks.filterIsInstance<EmbedBlock.Author>().firstOrNull()?.icon
}

private fun replyEmbedHeading(embed: ChatEmbed): String =
    embed.blocks.filterIsInstance<EmbedBlock.Title>().firstOrNull()?.text
        ?: embed.blocks.filterIsInstance<EmbedBlock.Author>().firstOrNull()?.name
        ?: embed.site.name

private fun formatReplyVoiceMs(ms: Long): String {
    val secs = (ms + 500L) / 1000L
    return "${secs / 60L}:${(secs % 60L).toString().padStart(2, '0')}"
}

/** Leaf composable isolating [VoicePlayback.status] reads to playable reply voice chips. */
@Composable private fun ReplyVoiceChip(attachment: ChatAttachment, label: String) {
    val context = LocalContext.current
    val activeVoice = VoicePlayback.status
    val playing = activeVoice.id == attachment.id && activeVoice.playing
    Row(
        Modifier.clip(ItemShape).background(SurfaceRaised).border(1.dp, Border, ItemShape)
            .clickable(role = Role.Button, onClickLabel = if (playing) "Pause voice message" else "Play voice message") {
                VoicePlayback.toggle(context, attachment.id, { attachment.url }) {}
            }
            .padding(horizontal = 8.dp, vertical = 5.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val icon = if (playing) R.drawable.media_pause else R.drawable.media_play
        Icon(painterResource(icon), null, Modifier.size(13.dp), tint = TerracottaBright)
        Text(label, color = Text, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/**
 * Clickable bottom shelf for all attachments, GIFs, voice messages and link embeds on a
 * quoted message (shared by the composer reply card and sent reply quotes). Shows every
 * item without +N truncation so users can inspect photos, re-listen to voice notes, or
 * open files and link previews directly without losing their reply draft.
 */
@kotlin.OptIn(ExperimentalLayoutApi::class)
@Composable internal fun ReplyMediaShelf(reference: MessageReply, hidden: Boolean) {
    if (hidden || reference.deleted) return
    val visuals = remember(reference.attachments) { reference.attachments.filter { it.kind == "image" || it.kind == "video" } }
    val nonVisuals = remember(reference.attachments) { reference.attachments.filter { it.kind != "image" && it.kind != "video" } }
    val gif = reference.gif
    val embeds = reference.embeds
    if (visuals.isEmpty() && gif == null && nonVisuals.isEmpty() && embeds.isEmpty()) return

    val context = LocalContext.current
    val uriHandler = LocalUriHandler.current
    val host = LocalMediaViewerHost.current
    val open: (String) -> Unit = { url -> runCatching { uriHandler.openUri(url) } }
    var viewer by remember(reference.id) { mutableStateOf<ViewerPages?>(null) }
    val preferWebp = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
    val viewerAttachments = remember(visuals, gif) {
        buildList {
            addAll(visuals.filter { !it.unavailable && it.state == AttachmentState.READY && it.url != null })
            gif?.mediaViewerAttachment(preferWebp)?.let(::add)
        }
    }
    val openViewerAt: (String) -> Unit = { clickedId ->
        val revealedIds = viewerAttachments.filter { it.id == clickedId }.mapTo(mutableSetOf()) { it.id }
        val pages = viewerPages(viewerAttachments, clickedId, revealedIds)
        if (pages != null) {
            if (host != null) host.open = OpenViewer(pages, reference.author.name, {}, null)
            else viewer = pages
        }
    }

    Column(Modifier.fillMaxWidth().padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (visuals.isNotEmpty() || gif != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                visuals.forEach { attachment ->
                    val source = replyAttachmentPreviewUrl(attachment)
                    var failed by remember(attachment.id, source) { mutableStateOf(false) }
                    val canOpen = !attachment.unavailable && attachment.state == AttachmentState.READY && attachment.url != null
                    Box(
                        Modifier.size(52.dp).clip(ItemShape).background(SurfaceRaised)
                            .border(1.dp, Border, ItemShape)
                            .then(if (canOpen) Modifier.clickable(role = Role.Button, onClickLabel = "View ${if (attachment.spoiler) "spoiler attachment" else attachment.name}") { openViewerAt(attachment.id) } else Modifier),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (source != null && !failed) {
                            AttachmentImage(attachment, source, "reply", Modifier.fillMaxSize(), ContentScale.Crop, { _, _ -> failed = true })
                            if (attachment.kind == "video") {
                                Box(Modifier.size(20.dp).clip(CircleShape).background(Color(0xBD090A0C)), contentAlignment = Alignment.Center) {
                                    Icon(painterResource(R.drawable.lucide_play), null, Modifier.size(10.dp), tint = Color.White)
                                }
                            }
                        } else if (attachment.spoiler) {
                            Icon(painterResource(R.drawable.lucide_eye_off), "Spoiler attachment", Modifier.size(16.dp), tint = TextMuted)
                        } else if (attachment.kind == "video") {
                            Icon(painterResource(R.drawable.lucide_play), attachment.name, Modifier.size(16.dp), tint = TextMuted)
                        } else {
                            Icon(painterResource(R.drawable.lucide_file_text), attachment.name, Modifier.size(16.dp), tint = TextMuted)
                        }
                    }
                }
                if (gif != null) {
                    val gifAttachment = remember(gif) { gif.mediaViewerAttachment(preferWebp) }
                    val thumb = gif.still ?: gif.webp ?: gif.gif
                    Box(
                        Modifier.size(52.dp).clip(ItemShape).background(SurfaceRaised)
                            .border(1.dp, Border, ItemShape)
                            .then(if (gifAttachment != null) Modifier.clickable(role = Role.Button, onClickLabel = "View ${gif.label}") { openViewerAt(gifAttachment.id) } else Modifier),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (thumb != null) {
                            // The still KLIPY request MessageGif makes, so both share the attachment loader's caches.
                            val request = remember(thumb) { AttachmentImages.request(context, thumb, "klipy:$thumb") }
                            AsyncImage(model = request, contentDescription = gif.label, imageLoader = AttachmentImages.loader(context), modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                        }
                        Text(
                            if (gif.sticker) "Sticker" else "GIF",
                            Modifier.align(Alignment.BottomStart).padding(3.dp).clip(SmallShape).background(Color(0xC2090A0C)).padding(horizontal = 4.dp, vertical = 1.dp),
                            color = Color.White, fontSize = 9.sp, fontWeight = FontWeight.Bold, lineHeight = 11.sp,
                        )
                    }
                }
            }
        }
        if (nonVisuals.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                nonVisuals.forEach { attachment ->
                    val playableVoice = attachment.isVoiceMessage && !attachment.spoiler && !attachment.unavailable && attachment.state == AttachmentState.READY && attachment.url != null
                    val openableFile = !attachment.isVoiceMessage && !attachment.spoiler && !attachment.unavailable && attachment.state == AttachmentState.READY && attachment.url != null
                    val label = when {
                        attachment.spoiler && attachment.isVoiceMessage -> "Spoiler voice message"
                        attachment.spoiler -> "Spoiler attachment"
                        attachment.unavailable -> "Unavailable attachment"
                        attachment.isVoiceMessage -> attachment.durationMs?.let { "Voice · ${formatReplyVoiceMs(it)}" } ?: VoiceMessages.LABEL
                        attachment.size > 0 -> "${attachment.name} · ${AttachmentPolicy.formatBytes(attachment.size)}"
                        else -> attachment.name
                    }
                    if (playableVoice) {
                        ReplyVoiceChip(attachment, label)
                    } else {
                        Row(
                            Modifier.clip(ItemShape).background(SurfaceRaised).border(1.dp, Border, ItemShape)
                                .then(
                                    if (openableFile) Modifier.clickable(role = Role.Button, onClickLabel = "Open ${attachment.name}") {
                                        attachment.url?.let(open)
                                    } else Modifier,
                                )
                                .padding(horizontal = 8.dp, vertical = 5.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            val icon = when {
                                attachment.spoiler -> R.drawable.lucide_eye_off
                                attachment.isVoiceMessage -> R.drawable.lucide_mic
                                else -> R.drawable.lucide_file_text
                            }
                            Icon(painterResource(icon), null, Modifier.size(13.dp), tint = TextMuted)
                            Text(label, color = if (openableFile) Text else TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
        embeds.forEach { embed ->
            val thumb = remember(embed) { replyEmbedThumb(embed) }
            val heading = remember(embed) { replyEmbedHeading(embed) }
            val siteText = if (embed.site.name == embed.site.domain) embed.site.name else "${embed.site.name} · ${embed.site.domain}"
            Row(
                Modifier.fillMaxWidth().clip(ItemShape).background(SurfaceRaised).border(1.dp, Border, ItemShape)
                    .clickable(role = Role.Button, onClickLabel = "Open ${embed.site.name}: $heading") { open(embed.url) }
                    .padding(horizontal = 7.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (thumb != null) {
                    // The request EmbedPicture makes for the same embed image.
                    val request = remember(thumb) { AttachmentImages.request(context, thumb, "embed:$thumb") }
                    AsyncImage(model = request, contentDescription = null, imageLoader = AttachmentImages.loader(context), modifier = Modifier.size(34.dp).clip(RoundedCornerShape(6.dp)).background(Surface), contentScale = ContentScale.Crop)
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                    Text(siteText, color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(heading, color = Text, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Icon(painterResource(R.drawable.lucide_external_link), null, Modifier.size(12.dp), tint = TextMuted)
            }
        }
    }
    viewer?.let { pages ->
        MediaViewer(pages, viewerAttachments, reference.author.name, close = { viewer = null }, open = open, onLoadFailed = { _, _ -> }, hideSpoiler = {})
    }
}

@Composable internal fun AttachmentImage(
    attachment: ChatAttachment, data: String?, variant: String, modifier: Modifier, scale: ContentScale,
    onLoadFailed: (ChatAttachment, Int?) -> Unit,
    animate: Boolean = false,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val loader = AttachmentImages.loader(context)
    val previewKey = remember(attachment.id) { MemoryCache.Key("preview:${attachment.id}") }
    val local = remember(data) { data != null && data.toUri().scheme !in setOf("http", "https") }
    val request = remember(data, attachment.id, variant, animate, local) {
        // Local pixels are a placeholder, never the cached result of a server request.
        val key = "${attachment.id}:$variant" + (if (local) ":local" else "") + (if (animate) ":animated" else "")
        AttachmentImages.request(context, data, key).newBuilder().apply {
            placeholderMemoryCacheKey(previewKey)
            fallback { loader.memoryCache?.get(previewKey)?.image }
            error { loader.memoryCache?.get(previewKey)?.image }
            if (animate) decoderFactory(if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) AnimatedImageDecoder.Factory() else GifDecoder.Factory())
        }.build()
    }
    var animatable by remember(request) { mutableStateOf<android.graphics.drawable.Animatable?>(null) }
    PauseAnimatableWhenHidden(animatable)
    AsyncImage(
        model = request, contentDescription = attachment.name, imageLoader = loader,
        modifier = modifier, contentScale = scale,
        onSuccess = { state ->
            val image = state.result.image
            animatable = if (animate) image.animatableOrNull(context.resources) else null
            // Retain only preview/local stills or the first frame of an animated drawable so
            // steady-state inline images are not double-counted against Coil's memory budget.
            if (image.shareable) {
                if (local || variant == "preview") {
                    loader.memoryCache?.set(previewKey, MemoryCache.Value(image))
                }
            } else if (loader.memoryCache?.get(previewKey) == null) {
                val drawable = image.asDrawable(context.resources)
                val firstFrame = (drawable as? android.graphics.drawable.AnimationDrawable)
                    ?.takeIf { it.numberOfFrames > 0 }
                    ?.let { (it.getFrame(0) as? android.graphics.drawable.BitmapDrawable)?.bitmap }
                if (firstFrame != null) {
                    loader.memoryCache?.set(previewKey, MemoryCache.Value(firstFrame.asImage()))
                } else if (attachment.previewUrl == null) {
                    val copy = drawable.constantState?.newDrawable(context.resources)?.mutate()
                    if (copy != null) {
                        scope.launch(Dispatchers.Default) {
                            runCatching {
                                val iw = copy.intrinsicWidth.coerceAtLeast(1)
                                val ih = copy.intrinsicHeight.coerceAtLeast(1)
                                val maxEdge = 360
                                val scaleDown = minOf(1f, maxEdge.toFloat() / maxOf(iw, ih).toFloat())
                                val targetW = (iw * scaleDown).toInt().coerceAtLeast(1)
                                val targetH = (ih * scaleDown).toInt().coerceAtLeast(1)
                                copy.toBitmap(targetW, targetH).asImage()
                            }.getOrNull()?.let { still ->
                                loader.memoryCache?.set(previewKey, MemoryCache.Value(still))
                            }
                        }
                    }
                }
            }
        },
        onError = { error ->
            animatable = null
            if (data != null) onLoadFailed(attachment, error.result.throwable.httpStatus())
        },
    )
}

/** [busy] shows a spinner: a percent, or -1 while the percent is unknown. */
@Composable private fun FileCard(
    attachment: ChatAttachment, onClick: (() -> Unit)?, icon: Int = R.drawable.lucide_file_text,
    detail: String? = null, error: Boolean = false, busy: Int? = null,
) {
    val muted = attachment.unavailable || error
    val text = detail ?: when {
        attachment.unavailable -> "File removed"
        attachment.kind == "audio" -> listOfNotNull(durationLabel(attachment.durationMs), AttachmentPolicy.formatBytes(attachment.size)).joinToString(" · ")
        else -> AttachmentPolicy.formatBytes(attachment.size)
    }
    Surface(
        // Clipped first, so the press ripple keeps the card's corners.
        Modifier.widthIn(max = 360.dp).fillMaxWidth().heightIn(min = 48.dp).clip(CardShape)
            .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClickLabel = "Open ${attachment.name}", onClick = onClick) else Modifier),
        shape = CardShape, color = if (muted) Color.Transparent else Surface,
        border = BorderStroke(1.dp, if (error) ErrorText.copy(alpha = 0.6f) else Border),
    ) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (busy != null) Spinner(busy.takeIf { it >= 0 }, Modifier.size(18.dp))
            else Icon(painterResource(if (muted) R.drawable.lucide_file_text else icon), null, Modifier.size(18.dp), tint = if (muted) TextMuted else Text)
            Column(Modifier.weight(1f)) {
                Text(attachment.name, color = if (muted) TextMuted else Text, fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(text, color = if (error) ErrorText else TextMuted, fontSize = 11.sp)
            }
        }
    }
}

@Composable private fun ViewerFrame(title: String, close: () -> Unit, actions: @Composable RowScope.() -> Unit, content: @Composable BoxScope.() -> Unit) {
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.fillMaxSize().swipeCancelsPresses().background(Blackout).semantics { paneTitle = title }) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f).semantics { heading() }, color = Text, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                actions()
                val interactions = remember { MutableInteractionSource() }
                IconButton(close, Modifier.semantics { contentDescription = "Close viewer" }, interactionSource = interactions) { Icon(painterResource(R.drawable.lucide_x), null, Modifier.iconMotion(IconMotion.Close, interactions), tint = Text) }
            }
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center, content = content)
        }
    }
}

/** In-app audio playback; a failed load asks for fresh URLs once, then offers the browser. */
@OptIn(UnstableApi::class)
@Composable private fun MediaPlayerDialog(attachment: ChatAttachment, close: () -> Unit, open: (String) -> Unit, onLoadFailed: (ChatAttachment, Int?) -> Unit) {
    val url = attachment.url ?: return
    val playback = rememberAttachmentPlayback(attachment, url, silent = false, onLoadFailed) { playWhenReady = true }
    val player = playback.player
    ViewerFrame(attachment.name, close, actions = { TextButton({ open(url) }) { Text("Open", color = Text) } }) {
        AndroidView(
            factory = { PlayerView(it).apply { useController = true; setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING) } },
            update = { it.player = player },
            onRelease = { it.player = null },
            modifier = Modifier.fillMaxSize(),
        )
        if (playback.failed) Text("This file could not be played.", Modifier.align(Alignment.TopCenter).padding(12.dp), color = ErrorText, fontSize = 12.sp)
    }
}

/** A staged file's open editor, on [tool], or viewing (its preview) when that is null, as a tap or Edit opens it. */
internal data class OpenEditor(val key: String, val tool: EditTool? = null)

/** What a staged file offers from its menus (the long press, and the Edit button of a file the app can't preview). */
internal enum class DraftAction { EDIT, SPOILER, REMOVE }

/**
 * A staged file's menu, top to bottom: Edit when the app can preview the file ([previewable]; it
 * opens [AttachmentEditor], viewing), the spoiler toggle where the composer offers it ([spoiler]), then Remove;
 * nothing while the files are locked (sending). The Edit button of a file without a preview opens
 * this menu with [previewable] false.
 */
internal fun draftMenuActions(previewable: Boolean, spoiler: Boolean, enabled: Boolean): List<DraftAction> =
    if (enabled) listOfNotNull(DraftAction.EDIT.takeIf { previewable }, DraftAction.SPOILER.takeIf { spoiler }, DraftAction.REMOVE) else emptyList()

/** [action]'s menu text for a file that is marked as a spoiler when [spoiler]. */
internal fun draftMenuLabel(action: DraftAction, spoiler: Boolean): String = when (action) {
    DraftAction.EDIT -> "Edit"
    DraftAction.SPOILER -> if (spoiler) "Remove spoiler" else "Mark as spoiler"
    DraftAction.REMOVE -> "Remove attachment"
}

/** [action]'s accessible name for the file called [name], which is marked as a spoiler when [spoiler]. */
internal fun draftActionLabel(action: DraftAction, name: String, spoiler: Boolean): String = when (action) {
    DraftAction.SPOILER -> if (spoiler) "Remove spoiler from $name" else "Mark as spoiler: $name"
    DraftAction.EDIT -> "Edit $name"
    DraftAction.REMOVE -> "Remove $name"
}

/**
 * What a busy staged file is doing, for its accessible description (the tile itself shows a ring
 * around Remove): "Failed", "Preparing 42%" / "Preparing…" while compressing, "Uploading 42%";
 * null when it is neither busy nor failed.
 */
internal fun draftStatusLabel(draft: DraftAttachmentUi, busy: Boolean): String? = when {
    draft.error != null -> "Failed"
    !busy -> null
    draft.compressing -> if (draft.progress > 0f) "Preparing ${(draft.progress * 100).toInt()}%" else "Preparing…"
    else -> "Uploading ${(draft.progress * 100).toInt()}%"
}

/**
 * The Remove ring's fill for a busy staged file: compression progress while it is prepared,
 * otherwise upload progress; null (an indeterminate ring) while that progress is not known yet.
 */
internal fun draftRingProgress(draft: DraftAttachmentUi): Float? = draft.progress.takeIf { it > 0f }?.coerceAtMost(1f)

/**
 * The picture a spoilered staged file blurs: its thumbnail (an edited file's render), else a
 * picked image itself; an edited one never falls back to its unedited original. Null shows the
 * neutral cover.
 */
internal fun draftSpoilerSource(draft: DraftAttachmentUi): String? {
    if (draft.kind != "image" && draft.kind != "video" || draft.error != null || draft.attachment?.unavailable == true) return null
    return draft.thumbnail ?: when {
        draft.kind != "image" -> null
        draft.edit != null -> draft.localUrl
        else -> draft.pickedImage ?: draft.localUrl ?: draft.pickedUri
    }
}

/** What a staged file's editor shows while viewing: [uri] played as a video, or as a still. */
internal data class DraftPreviewMedia(val uri: String, val video: Boolean)

/**
 * An edited file shows what will be sent, or the editor's still render of it until that is
 * prepared, never its unedited original; an unedited one shows the original. Null while nothing is ready.
 */
internal fun draftPreviewMedia(draft: DraftAttachmentUi): DraftPreviewMedia? {
    val video = draft.editKind == "video"
    return when {
        draft.edit == null -> (draft.original ?: draft.pickedUri)?.let { DraftPreviewMedia(it, video) }
        draft.localUrl != null -> DraftPreviewMedia(draft.localUrl, video)
        else -> draft.thumbnail?.let { DraftPreviewMedia(it, video = false) }
    }
}

/** Shown from Send/Save until the composer's staged files have uploaded. */
@Composable internal fun UploadWaitNotice(editing: Boolean = false) = Text(
    if (editing) "Uploading… Your edit saves when every file is ready." else "Uploading… Your message sends when every file is ready.",
    Modifier.padding(bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 12.sp,
)

/**
 * Compact composer previews shared by message and profile uploads; never scroll sideways. Each
 * tile has two corner buttons, diagonal from each other so a mis-tap can't remove: a round ✕
 * Remove (top right) and an Edit pill (bottom left). While a file prepares or uploads, the tile
 * dims under a centred progress ring.
 * With [edit], images and videos the editor can open preview in the app: Edit or a tap opens
 * [AttachmentEditor] on the original, viewing with no tool chosen (covered as recipients see it while
 * a spoiler), one screen that also crops, draws and adds text, toggles the spoiler ([toggleSpoiler])
 * and removes the file; a saved change arrives as the draft key, the edit (null for the original)
 * and its render. Other files
 * preview in the system viewer, and their Edit opens a menu with the spoiler toggle and Remove.
 * A long press offers the same choices. Files that upload on Send ([uploadOnSend]) offer Retry
 * only when preparing them failed.
 */
@kotlin.OptIn(ExperimentalLayoutApi::class)
@Composable internal fun DraftAttachmentStrip(
    drafts: List<DraftAttachmentUi>, remove: (String) -> Unit, retry: ((String) -> Unit)? = null,
    enabled: Boolean = true, uploadOnSend: Boolean = false, sending: Boolean = false,
    edit: ((String, AttachmentEdit?, Bitmap?) -> Unit)? = null,
    toggleSpoiler: ((String) -> Unit)? = null,
    /** Fetches a synced tile's file (another device picked it) so the editor can open it. */
    download: ((String) -> Unit)? = null,
) {
    var editing by remember { mutableStateOf<OpenEditor?>(null) }
    editing?.let { open ->
        val draft = drafts.find { it.key == open.key }
        val source = draft?.original ?: draft?.pickedUri
        val kind = draft?.editKind
        // A synced tile's file downloads first; the editor opens once it arrives, and a failure closes it (the tile shows Failed).
        if (draft != null && draft.synced && source == null && draft.error == null && kind != null && edit != null && download != null) {
            LaunchedEffect(open.key) { download(open.key) }
        }
        // One screen for viewing and editing; the spoiler reads live from the draft, so the toggle shows at once.
        else if (draft != null && source != null && kind != null && edit != null) {
            val cover = draftSpoilerSource(draft)
            AttachmentEditor(
                source, kind, draft.name, draft.edit, cancel = { editing = null },
                save = { change, preview -> editing = null; edit(open.key, change, preview) },
                initialTool = open.tool,
                editable = enabled,
                media = draftPreviewMedia(draft),
                spoiler = draft.spoiler,
                spoilerSource = cover,
                coverKey = "draft:${draft.key}:$cover:spoiler",
                toggleSpoiler = toggleSpoiler?.let { toggle -> { toggle(open.key) } },
                remove = { editing = null; remove(open.key) },
            )
        } else SideEffect { editing = null }
    }
    if (drafts.isEmpty()) return
    val context = LocalContext.current
    val open: (String) -> Unit = { url ->
        runCatching {
            val uri = url.toUri()
            val intent = if (uri.scheme == "content") {
                Intent(Intent.ACTION_VIEW).setDataAndType(uri, context.contentResolver.getType(uri) ?: "*/*")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } else Intent(Intent.ACTION_VIEW, uri)
            context.startActivity(intent)
        }.onFailure {
            Toast.makeText(context, "No app is available to preview this file.", Toast.LENGTH_SHORT).show()
        }
    }
    // A staged recording is a voice chip above the file tiles.
    val (voices, files) = drafts.partition { it.voice }
    Column(Modifier.fillMaxWidth()) {
        voices.forEach { draft -> key(draft.key) {
            StagedVoiceChip(draft, remove, retry?.takeIf { !uploadOnSend }, enabled,
                busy = draft.attachment == null && draft.error == null)
            Spacer(Modifier.height(8.dp))
        } }
        if (files.isEmpty()) return@Column
        val failed = files.count { it.error != null }
        if (failed > 0) Text(
            if (failed == 1) "1 file failed to upload. Send will retry it, or you can remove it."
            else "$failed files failed to upload. Send will retry them, or you can remove them.",
            Modifier.fillMaxWidth().padding(bottom = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp,
        )
        BoxWithConstraints(Modifier.fillMaxWidth().padding(bottom = 8.dp).semantics { contentDescription = "Files to send" }) {
            val columns = ((maxWidth.value + 8f) / 98f).toInt().coerceIn(1, 4)
            val tileSize = minOf(104.dp, (maxWidth - 8.dp * (columns - 1)) / columns)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp), maxItemsInEachRow = columns) {
                // Keyed, so each tile arrives once and keeps its own progress animation.
                files.forEach { draft -> key(draft.key) {
                    // The open menu's choices: the long press's, or Edit's for a file without a preview.
                    var menu by remember { mutableStateOf<List<DraftAction>>(emptyList()) }
                    LaunchedEffect(enabled) { if (!enabled) menu = emptyList() }
                    Surface(Modifier.entrance(MOTION_BASE, scale = 0.94f).size(tileSize), shape = CardShape, color = Surface, border = BorderStroke(1.dp, if (draft.error != null) ErrorText.copy(alpha = 0.6f) else Border)) {
                        Box(Modifier.fillMaxSize()) {
                            // Files the editor can open preview in the app, with its tools; the system viewer can't host them.
                            val previewable = edit != null && draft.editKind != null
                            // An edited file never previews its unedited original.
                            val url = if (draft.edit != null) null else draft.pickedUri ?: draft.attachment?.url
                            val busy = draft.attachment == null && draft.error == null && (!uploadOnSend || sending || draft.compressing)
                            val status = draftStatusLabel(draft, busy)
                            val accessibleName = if (draft.spoiler) "spoiler attachment" else draft.name
                            // Profile files retry from the tile only when preparing them (an edit) failed; Send retries uploads.
                            val retriable = enabled && draft.error != null && retry != null && (!uploadOnSend || draft.localUrl == null)
                            val spoilerAvailable = toggleSpoiler != null
                            Box(Modifier.fillMaxSize().combinedClickable(
                                enabled = previewable || url != null || enabled, role = Role.Button, onClickLabel = "Preview $accessibleName",
                                onClick = { if (previewable) editing = OpenEditor(draft.key) else url?.let(open) },
                                onLongClickLabel = "Attachment options",
                                onLongClick = if (enabled) ({ menu = draftMenuActions(previewable, spoilerAvailable, enabled) }) else null,
                            ).semantics {
                                contentDescription = listOfNotNull(accessibleName, if (draft.spoiler) status else draft.error ?: status).joinToString(", ")
                                if (draft.spoiler) stateDescription = "Spoiler"
                            }, contentAlignment = Alignment.Center) {
                                val thumbnail = draft.thumbnail
                                if (draft.spoiler) {
                                    val source = draftSpoilerSource(draft)
                                    SpoilerThumbnail(source, "draft:${draft.key}:$source:spoiler")
                                }
                                else if (thumbnail != null) AsyncImage(
                                    // Keyed by the file too, so an edited thumbnail never shows the picture it replaced.
                                    model = remember(thumbnail) { AttachmentImages.request(context, thumbnail, "draft:${draft.key}:$thumbnail") },
                                    contentDescription = null, imageLoader = AttachmentImages.loader(context), modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Crop,
                                ) else if (draft.kind != "video") Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Icon(painterResource(if (draft.kind == "audio") R.drawable.lucide_play else R.drawable.lucide_file_text), null, Modifier.size(18.dp), tint = TextMuted)
                                    Text(when (draft.kind) { "image" -> "Image"; "audio" -> "Audio"; else -> "File" }, color = TextMuted, fontSize = 11.sp)
                                }
                                // Retry takes the centre on a failed file and the progress ring on a busy one; otherwise a
                                // spoiler shows a crossed-out eye and a video its play mark.
                                if (draft.spoiler && !retriable && !busy) Icon(painterResource(R.drawable.lucide_eye_off), null, Modifier.size(20.dp), tint = Text)
                                else if (draft.kind == "video" && !retriable && !busy) Box(Modifier.size(32.dp).background(Blackout.copy(alpha = 0.32f), CircleShape), contentAlignment = Alignment.Center) {
                                    Icon(painterResource(R.drawable.lucide_play), "Video", Modifier.size(16.dp), tint = Text.copy(alpha = 0.72f))
                                }
                            }
                            // Preparing and uploading dim the tile under a centred ring, shown even while locked for sending.
                            // Once uploaded, they fade out rather than snapping to the bright tile.
                            // Spelled out: inside FlowRow's Box the RowScope overload would win and cannot be called.
                            androidx.compose.animation.AnimatedVisibility(
                                busy, Modifier.matchParentSize(), enter = EnterTransition.None,
                                exit = if (reducedMotion()) ExitTransition.None else fadeOut(tween(MOTION_FAST, easing = EaseOut)),
                            ) { DraftProgressOverlay(if (busy) draftRingProgress(draft) else 1f, Modifier.fillMaxSize()) }
                            // A synced file downloading for the editor spins until it opens.
                            if (!busy && editing?.key == draft.key && draft.synced && draft.original == null && draft.error == null)
                                DraftProgressOverlay(null, Modifier.matchParentSize())
                            if (enabled) {
                                // Editing works on the local original, so Edit is offered as soon as the file is known
                                // editable; a file with no preview has it only while it can be marked as a spoiler.
                                if (previewable || spoilerAvailable) DraftTileButton(
                                    R.drawable.lucide_pencil, draftActionLabel(DraftAction.EDIT, accessibleName, draft.spoiler), Alignment.BottomStart,
                                    Modifier.align(Alignment.BottomStart), text = "Edit",
                                ) { if (previewable) editing = OpenEditor(draft.key) else menu = draftMenuActions(previewable = false, spoiler = spoilerAvailable, enabled = enabled) }
                                // Stays usable while busy: removing cancels the preparation or upload.
                                DraftTileButton(
                                    R.drawable.lucide_x, draftActionLabel(DraftAction.REMOVE, accessibleName, draft.spoiler), Alignment.TopEnd,
                                    Modifier.align(Alignment.TopEnd),
                                ) { remove(draft.key) }
                            }
                            // Drawn last, so Retry (harmless) wins where its target meets a corner's.
                            if (retriable) DraftTileButton(
                                R.drawable.lucide_rotate_cw, "Retry uploading $accessibleName", Alignment.Center, Modifier.align(Alignment.Center),
                                face = 30.dp, iconSize = 16.dp, inset = 0.dp, container = Action, content = OnAction, outline = null, overlay = Blackout,
                                elevated = false,
                            ) { retry?.invoke(draft.key) }
                            // Menus open from the tile's bottom-left corner, beside Edit.
                            Box(Modifier.align(Alignment.BottomStart)) {
                                DropdownMenu(menu.isNotEmpty() && enabled, { menu = emptyList() }, containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
                                    menu.forEach { action ->
                                        DropdownMenuItem(
                                            text = { Text(draftMenuLabel(action, draft.spoiler), fontSize = 13.sp, color = if (action == DraftAction.REMOVE) ErrorText else Text) },
                                            leadingIcon = {
                                                when (action) {
                                                    DraftAction.EDIT -> MenuItemIcon(R.drawable.lucide_pencil)
                                                    DraftAction.SPOILER -> MenuItemIcon(if (draft.spoiler) R.drawable.lucide_eye else R.drawable.lucide_eye_off)
                                                    DraftAction.REMOVE -> MenuItemIcon(R.drawable.lucide_trash_2, ErrorText)
                                                }
                                            },
                                            onClick = {
                                                menu = emptyList()
                                                if (enabled) {
                                                    when (action) {
                                                        DraftAction.EDIT -> { editing = OpenEditor(draft.key) }
                                                        DraftAction.SPOILER -> { toggleSpoiler?.invoke(draft.key) }
                                                        DraftAction.REMOVE -> { remove(draft.key) }
                                                    }
                                                }
                                            },
                                            enabled = enabled,
                                        )
                                    }
                                }
                            }
                        }
                    }
                } }
            }
        }
    }
}

/** The ✕ and Edit glyphs always sit on the dark face, so they stay this white in every theme. */
private val TileFaceInk = Color(0xFFF4F4F6)

/**
 * A button on a staged file's tile: a [face]-high circle (or, with [text], a pill holding the icon
 * and the word) sitting [inset] from the tile's edges at [corner], inside a 48dp touch target
 * anchored to that corner (place it with [modifier]). It floats on a soft shadow when [elevated].
 * Hovering and pressing tint the face with [overlay]; keyboard focus rings it in the focus colour.
 */
@Composable private fun DraftTileButton(
    icon: Int, label: String, corner: Alignment, modifier: Modifier, text: String? = null,
    face: Dp = 24.dp, iconSize: Dp = 12.dp, inset: Dp = 6.dp,
    container: Color = Blackout.copy(alpha = 0.72f), content: Color = TileFaceInk,
    outline: Color? = Color.White.copy(alpha = 0.2f), overlay: Color = Color.White, elevated: Boolean = true,
    onClick: () -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val pressed by interaction.collectIsPressedAsState()
    val focused by interaction.collectIsFocusedAsState()
    Box(
        modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
            .clickable(interaction, indication = null, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = corner,
    ) {
        Box(
            Modifier.padding(inset).then(if (text == null) Modifier.size(face) else Modifier.heightIn(min = face))
                .then(if (elevated) Modifier.shadow(3.dp, CircleShape, clip = false, ambientColor = Color.Black.copy(alpha = 0.35f), spotColor = Color.Black.copy(alpha = 0.35f)) else Modifier)
                .background(container, CircleShape)
                .background(overlay.copy(alpha = if (pressed) 0.2f else if (hovered) 0.12f else 0f), CircleShape)
                .then(if (outline != null) Modifier.border(1.dp, outline, CircleShape) else Modifier)
                .drawWithContent {
                    drawContent()
                    if (focused) {
                        val width = 2.dp.toPx()
                        drawRoundRect(
                            Terracotta, Offset(-width, -width), Size(size.width + 2 * width, size.height + 2 * width),
                            CornerRadius(size.height / 2 + width), style = Stroke(width),
                        )
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            if (text == null) Icon(painterResource(icon), null, Modifier.size(iconSize), tint = content)
            else Row(Modifier.padding(start = 7.dp, end = 9.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(painterResource(icon), null, Modifier.size(iconSize), tint = content)
                // The button's label already names it; the word is only drawn.
                Text(text, Modifier.clearAndSetSemantics {}, color = content, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
            }
        }
    }
}

/**
 * A busy tile's dimming scrim and centred progress ring: [progress] filled clockwise from 12
 * o'clock, gliding between updates, or a quarter arc spinning once a second while it is null (still
 * when motion is reduced). Decoration only: the tile's own description carries the status.
 */
@Composable private fun DraftProgressOverlay(progress: Float?, modifier: Modifier) {
    val still = reducedMotion()
    // Progress glides between updates instead of jumping.
    val fill by animateFloatAsState(progress ?: 0f, if (still) snap() else tween(MOTION_BASE, easing = LinearEasing), label = "draftRing")
    val spin = if (progress == null && !still) {
        val transition = rememberInfiniteTransition(label = "draftRingSpin")
        transition.animateFloat(0f, 360f, infiniteRepeatable(tween(1000, easing = LinearEasing)), label = "draftRingAngle")
    } else null
    Box(modifier.background(Blackout.copy(alpha = 0.45f)), contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(28.dp)) {
            val stroke = 3.dp.toPx()
            val diameter = size.minDimension - stroke
            val topLeft = Offset((size.width - diameter) / 2, (size.height - diameter) / 2)
            val arc = Size(diameter, diameter)
            drawArc(Color.White.copy(alpha = 0.25f), 0f, 360f, false, topLeft, arc, style = Stroke(stroke))
            val (start, sweep) = when {
                progress != null -> -90f to 360f * fill
                spin != null -> spin.value - 90f to 90f
                else -> -90f to 90f
            }
            drawArc(TileFaceInk, start, sweep, false, topLeft, arc, style = Stroke(stroke, cap = StrokeCap.Round))
        }
    }
}

/** A staged video with playback controls; it plays while the app is visible and not [paused], and pauses when it is stopped. */
@OptIn(UnstableApi::class)
@Composable internal fun DraftPreviewVideo(uri: String, paused: Boolean) {
    val context = LocalContext.current
    var failed by remember(uri) { mutableStateOf(false) }
    val player = remember(uri) {
        ExoPlayer.Builder(context.applicationContext).build().apply {
            setAudioAttributes(AudioAttributes.DEFAULT, true)
            setMediaItem(MediaItem.fromUri(uri))
            addListener(object : Player.Listener {
                override fun onPlayerError(error: PlaybackException) { failed = true }
            })
            prepare()
        }
    }
    DisposableEffect(player) { onDispose { player.release() } }
    val hold by rememberUpdatedState(paused)
    var started by remember(player) { mutableStateOf(false) }
    LifecycleStartEffect(player) {
        started = true
        player.playWhenReady = !hold
        onStopOrDispose { started = false; player.pause() }
    }
    // Covering it as a spoiler pauses it; uncovering resumes while the app is visible.
    LaunchedEffect(player, paused) { if (paused) player.pause() else if (started) player.playWhenReady = true }
    if (failed) return Text("This video can’t be played here.", Modifier.padding(24.dp), color = TextMuted, fontSize = 14.sp)
    AndroidView(
        factory = {
            PlayerView(it).apply {
                setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING)
                setShutterBackgroundColor(android.graphics.Color.TRANSPARENT)
            }
        },
        update = { it.player = player },
        onRelease = { it.player = null },
        modifier = Modifier.fillMaxSize(),
    )
}
