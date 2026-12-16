package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import chat.caper.android.data.EmojiPolicy
import chat.caper.android.data.PictureException
import chat.caper.android.data.PreparedPicture
import chat.caper.android.data.customEmojiKey
import chat.caper.android.data.customEmojiLabel
import chat.caper.android.data.emojiError
import chat.caper.android.data.friendlyError
import chat.caper.android.data.isCustomEmojiKey
import chat.caper.android.data.normalizedEmojiName
import chat.caper.android.data.typedEmojiName
import chat.caper.android.data.validEmojiName
import chat.caper.android.model.AppUiState
import chat.caper.android.model.CustomEmoji
import chat.caper.android.model.SpaceEmoji
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import chat.caper.android.model.SpaceEmojiList
import chat.caper.android.model.pictureOf
import chat.caper.android.ui.*
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * A reaction's emoji at [size]: the Twemoji artwork, or a space's custom emoji drawn whole
 * (letterboxed on a transparent background, never cropped or rounded) through the picture
 * cache, keyed by its asset and animating like profile pictures (a still first frame when
 * Remove animations is on). A custom emoji shows its `:name:` until its picture loads, and if it
 * can't. [contentDescription] names it for accessibility; null when the surrounding control does.
 */
@Composable internal fun ReactionEmoji(
    emoji: String, custom: CustomEmoji?, size: Dp, modifier: Modifier = Modifier, contentDescription: String? = null,
) {
    if (!isCustomEmojiKey(emoji)) {
        EmojiImage(emoji, contentDescription, modifier.size(size))
        return
    }
    val label = customEmojiLabel(custom)
    val picture = custom?.let { pictureOf(it.emojiAsset, it.emojiUrl) }
    // null while loading, then whether the picture is on screen.
    var loaded by remember(picture) { mutableStateOf<Boolean?>(null) }
    val described = if (contentDescription == null) Modifier.clearAndSetSemantics {}
    else Modifier.clearAndSetSemantics { this.contentDescription = contentDescription; role = Role.Image }
    Box(modifier.then(described).heightIn(min = size), contentAlignment = Alignment.Center) {
        if (picture == null || loaded != true) Text(
            label, fontSize = (size.value * 0.55f).coerceIn(10f, 14f).sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
        )
        if (picture != null && loaded != false) {
            val context = LocalContext.current
            val px = with(LocalDensity.current) { size.roundToPx() }.coerceIn(1, 1024)
            val animate = !reducedMotion()
            val request = remember(picture, px, animate) { pictureRequest(context, picture, px, animate, fit = true) }
            var animatable by remember(request) { mutableStateOf<android.graphics.drawable.Animatable?>(null) }
            PauseAnimatableWhenHidden(animatable)
            AsyncImage(
                model = request, contentDescription = null, imageLoader = AttachmentImages.loader(context),
                modifier = Modifier.size(size), contentScale = ContentScale.Fit,
                onSuccess = {
                    animatable = if (animate) it.result.image.animatableOrNull(context.resources) else null
                    loaded = true
                },
                onError = {
                    animatable = null
                    loaded = false
                },
            )
        }
    }
}

/** A space's tab in a reaction picker: its icon, or its initial while there is none. */
@Composable internal fun EmojiSpaceTab(name: String, iconAsset: String?, iconUrl: String?, size: Dp = 24.dp) {
    val corner = (size * 0.28f).coerceAtLeast(5.dp)
    Box(Modifier.size(size).clip(RoundedCornerShape(corner)).background(Border), contentAlignment = Alignment.Center) {
        SpaceTileFace(name, iconAsset, iconUrl, size, TextMuted, fontSize = (size.value * 0.5f).sp)
    }
}

private enum class AddEmojiStage { Idle, Preparing, Saving }

/**
 * Add emoji, from a reaction picker or a space's settings: choose a picture (prepared on the
 * device so it always fits), preview it, name it, choose the space when more than
 * one allows it, and save. A name clash keeps the upload, so another name sends only the name.
 */
@Composable internal fun AddEmojiDialog(viewModel: CaperViewModel, initialSpaceId: String?, close: () -> Unit) {
    val emojiSpaces by remember(viewModel) {
        viewModel.state.map { it.emojiSpaces }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = remember(viewModel) { viewModel.state.value.emojiSpaces })
    val allowed = remember(emojiSpaces) { emojiSpaces.orEmpty().filter { it.canCreate } }
    val epoch = remember { viewModel.accountEpoch }
    val context = LocalContext.current
    var spaceId by remember { mutableStateOf(initialSpaceId) }
    var picture by remember { mutableStateOf<PreparedPicture?>(null) }
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var stage by remember { mutableStateOf(AddEmojiStage.Idle) }
    // An upload kept after a name clash: (picture, space, asset).
    var uploaded by remember { mutableStateOf<Triple<PreparedPicture, String, String>?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { viewModel.loadEmojiSpaces() }
    val knownSpace = initialSpaceId?.let { id -> allowed.firstOrNull { it.id == id } }
    val targetSpace = knownSpace ?: allowed.singleOrNull()
    val showSpaceChooser = knownSpace == null && allowed.size > 1
    val chosen = knownSpace ?: allowed.firstOrNull { it.id == spaceId } ?: allowed.firstOrNull()
    val choose = rememberPictureDrawer("picture") { uri ->
        if (viewModel.accountEpoch != epoch || stage != AddEmojiStage.Idle) return@rememberPictureDrawer
        error = null
        stage = AddEmojiStage.Preparing
        scope.launch {
            try {
                val (prepared, suggested) = viewModel.prepareEmoji(uri)
                picture = prepared
                if (name.isBlank()) name = suggested
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: PictureException) {
                error = failure.message
            } catch (_: Exception) {
                error = "That picture couldn’t be opened. Try another one."
            } finally {
                stage = AddEmojiStage.Idle
            }
        }
    }
    fun submit() {
        val normalized = normalizedEmojiName(name)
        val current = picture ?: run { error = "Choose a picture first."; return }
        if (!validEmojiName(normalized)) { error = EmojiPolicy.NAME_RULE; return }
        val space = chosen ?: run { error = "You can’t add emoji to any of your spaces."; return }
        error = null
        stage = AddEmojiStage.Saving
        scope.launch {
            try {
                val previous = uploaded
                val asset = if (previous != null && previous.first === current && previous.second == space.id) previous.third
                else viewModel.uploadEmoji(epoch, space.id, current)
                uploaded = Triple(current, space.id, asset)
                viewModel.nameEmoji(epoch, space.id, asset, normalized)
                close()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Throwable) {
                error = emojiError(failure, space.id)
                stage = AddEmojiStage.Idle
            }
        }
    }
    val saving = stage == AddEmojiStage.Saving
    CaperDialog(
        "Add emoji",
        close,
        description = if (targetSpace == null) {
            if (chosen?.emojiSharing == true) "Everyone in the space can react with it, anywhere in Caper."
            else "Everyone in the space can react with it in that space."
        } else null,
        subtitle = targetSpace?.let { space ->
            {
                val scopeText = if (space.emojiSharing) " can react with it, anywhere in Caper." else " can react with it in this space."
                val inlineContent = mapOf(
                    "space-icon" to InlineTextContent(
                        Placeholder(16.sp, 16.sp, PlaceholderVerticalAlign.TextCenter),
                    ) {
                        EmojiSpaceTab(space.name, space.iconAsset, space.iconUrl, size = 16.dp)
                    },
                )
                Text(
                    buildAnnotatedString {
                        append("Everyone in ")
                        appendInlineContent("space-icon", " ")
                        append("\u00A0")
                        withStyle(SpanStyle(color = Text, fontWeight = FontWeight.SemiBold)) {
                            append(space.name)
                        }
                        append(scopeText)
                    },
                    modifier = Modifier.semantics {
                        contentDescription = "Everyone in ${space.name}$scopeText"
                    },
                    color = TextMuted,
                    fontSize = 12.sp,
                    lineHeight = 18.sp,
                    inlineContent = inlineContent,
                )
            }
        },
        busy = saving,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Picture", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = TextMuted)
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusCard)).background(SurfaceConversation)
                    .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusCard)).padding(14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                val animate = !reducedMotion()
                val request = remember(picture, animate) {
                    picture?.let { prepared ->
                        ImageRequest.Builder(context).data(prepared.bytes)
                            .apply { if (animate) decoderFactory(animatedDecoderFactory()) }.build()
                    }
                }
                Box(
                    Modifier.size(96.dp).clip(RoundedCornerShape(RadiusControl)).background(Blackout)
                        .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusControl)).padding(10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    if (request != null) AsyncImage(
                        model = request, contentDescription = "Preview", imageLoader = AttachmentImages.loader(context),
                        modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Fit,
                    ) else Icon(painterResource(R.drawable.lucide_image), null, Modifier.size(28.dp), tint = TextMuted)
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "Square images with transparent backgrounds work best. Larger images are resized automatically.",
                        color = TextMuted, fontSize = 11.sp, lineHeight = 15.sp,
                    )
                    OutlinedButton(
                        choose,
                        enabled = stage == AddEmojiStage.Idle,
                        shape = RoundedCornerShape(RadiusControl),
                        colors = neutralOutlinedButtonColors(),
                        border = BorderStroke(1.dp, Border),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    ) {
                        Text(when {
                            stage == AddEmojiStage.Preparing -> "Preparing…"
                            picture != null -> "Choose another"
                            else -> "Choose picture"
                        }, fontSize = 12.sp)
                    }
                }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Name", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = TextMuted)
            // The colons sit inside the field, around the name.
            val colon = @Composable { Text(":", Modifier.clearAndSetSemantics {}, color = TextMuted, fontWeight = FontWeight.Bold) }
            OutlinedTextField(
                name, { name = typedEmojiName(it); error = null }, Modifier.fillMaxWidth().semantics { contentDescription = "Emoji name" },
                enabled = !saving, singleLine = true, placeholder = { Text("party_parrot") }, prefix = colon, suffix = colon,
                shape = RoundedCornerShape(RadiusControl),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedContainerColor = Blackout,
                    unfocusedContainerColor = Blackout,
                    focusedBorderColor = TerracottaBright,
                    unfocusedBorderColor = BorderSubtle,
                ),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (stage == AddEmojiStage.Idle && picture != null && name.isNotBlank()) submit() }),
            )
        }
        if (showSpaceChooser) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Space", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = TextMuted)
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusCard)).background(SurfaceConversation)
                    .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusCard)).selectableGroup(),
            ) {
                allowed.forEachIndexed { index, space ->
                    if (index > 0) HorizontalDivider(color = BorderSubtle)
                    val selected = space.id == chosen?.id
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp)
                            .selectable(selected, enabled = !saving, role = Role.RadioButton) { spaceId = space.id }
                            .padding(horizontal = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected, null, enabled = !saving)
                        Spacer(Modifier.width(8.dp))
                        EmojiSpaceTab(space.name, space.iconAsset, space.iconUrl)
                        Spacer(Modifier.width(8.dp))
                        Text(space.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, enabled = !saving, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button(
                ::submit, enabled = stage == AddEmojiStage.Idle && picture != null && name.isNotBlank() && chosen != null,
                shape = MaterialTheme.shapes.small, colors = primaryButtonColors(),
            ) { PendingLabel("Save", "Saving…", saving) }
        }
    }
}

/**
 * Manage space → Emoji: the space's custom emoji and who added each, Add emoji when you may,
 * and rename or remove where the API allows it (any with `canManage`, your own with `canCreate`).
 */
@Composable internal fun SpaceEmojiSection(state: AppUiState, spaceId: String, viewModel: CaperViewModel) {
    val epoch = viewModel.accountEpoch
    val selfId = state.account?.id
    var list by remember(spaceId) { mutableStateOf<SpaceEmojiList?>(null) }
    var error by remember(spaceId) { mutableStateOf<String?>(null) }
    var editing by remember(spaceId) { mutableStateOf<String?>(null) }
    var draft by remember(spaceId) { mutableStateOf("") }
    var confirming by remember(spaceId) { mutableStateOf<SpaceEmoji?>(null) }
    var pending by remember(spaceId) { mutableStateOf(false) }
    var adding by remember(spaceId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    suspend fun reload() {
        try {
            list = viewModel.spaceEmojis(epoch, spaceId)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            error = friendlyError(failure, "Emoji are unavailable.")
        }
    }
    // Someone here adding one changes the pickers' list; reload alongside it.
    LaunchedEffect(spaceId, state.emojiSpaces) { reload() }
    fun run(action: suspend () -> Unit) {
        pending = true
        error = null
        scope.launch {
            try {
                action()
                reload()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Throwable) {
                error = emojiError(failure, spaceId)
            } finally {
                pending = false
            }
        }
    }
    fun editable(emoji: SpaceEmoji) = list?.let { it.canManage || (it.canCreate && emoji.creatorId != null && emoji.creatorId == selfId) } == true

    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Emoji", Modifier.weight(1f).semantics { heading() }, fontSize = 13.sp, fontWeight = FontWeight.Bold)
        if (list?.canCreate == true) OutlinedButton(
            { adding = true }, shape = MaterialTheme.shapes.small, colors = neutralOutlinedButtonColors(), border = BorderStroke(1.dp, Border),
        ) {
            Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(14.dp))
            Spacer(Modifier.width(6.dp))
            Text("Add emoji")
        }
    }
    Text(
        if (list?.emojiSharing == true) "Custom emoji that members can react with anywhere in Caper."
        else "Custom emoji that members can react with in this space.",
        color = TextMuted,
        fontSize = 11.sp,
    )
    val current = list
    if (current?.canManage == true) {
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusCard)).background(SurfaceConversation)
                .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusCard))
                .toggleable(value = current.emojiSharing, enabled = !pending, role = Role.Switch) { next ->
                    run {
                        val saved = viewModel.setEmojiSharing(epoch, spaceId, next)
                        list = list?.copy(emojiSharing = saved)
                    }
                }
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                "Let members use this space’s emoji in other spaces and DMs",
                Modifier.weight(1f),
                fontSize = 12.sp,
                color = Text,
            )
            Switch(checked = current.emojiSharing, onCheckedChange = null, enabled = !pending, colors = caperSwitchColors())
        }
    }
    error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
    if (current != null && current.emojis.isEmpty()) Text("No custom emoji yet.", color = TextMuted, fontSize = 12.sp)
    current?.emojis?.forEach { item ->
        val emoji = item.emoji
        key(emoji.id) {
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
                    ReactionEmoji(customEmojiKey(emoji.id), emoji, 32.dp)
                }
                Spacer(Modifier.width(10.dp))
                if (editing == emoji.id) {
                    fun save() {
                        val name = normalizedEmojiName(draft)
                        if (!validEmojiName(name)) { error = EmojiPolicy.NAME_RULE; return }
                        run { viewModel.renameEmoji(epoch, spaceId, emoji.id, name); editing = null }
                    }
                    OutlinedTextField(
                        draft, { draft = typedEmojiName(it) }, Modifier.weight(1f).semantics { contentDescription = "New name for :${emoji.name}:" },
                        enabled = !pending, singleLine = true,
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { if (!pending) save() }),
                    )
                    IconButton(::save, enabled = !pending) { Icon(painterResource(R.drawable.lucide_check), "Save name", Modifier.size(18.dp)) }
                    IconButton({ editing = null }) { Icon(painterResource(R.drawable.lucide_x), "Cancel rename", Modifier.size(18.dp)) }
                } else {
                    Column(Modifier.weight(1f)) {
                        Text(":${emoji.name}:", fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(item.addedBy, color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    if (editable(item)) {
                        IconButton({ draft = emoji.name; editing = emoji.id; error = null }, enabled = !pending) {
                            Icon(painterResource(R.drawable.lucide_pencil), "Rename :${emoji.name}:", Modifier.size(16.dp), tint = TextMuted)
                        }
                        IconButton({ confirming = item }, enabled = !pending) {
                            Icon(painterResource(R.drawable.lucide_trash_2), "Remove :${emoji.name}:", Modifier.size(16.dp), tint = TextMuted)
                        }
                    }
                }
            }
        }
    }
    if (adding) AddEmojiDialog(viewModel, spaceId) { adding = false }
    confirming?.let { item ->
        key(item.emoji.id) {
            ConfirmDialog(
                "Remove :${item.emoji.name}:?",
                "No one can start a new reaction with it. Reactions that already use it keep showing it.",
                "Remove", pending, { confirming = null }, pendingLabel = "Removing…", error = error, focusCancel = true,
            ) { run { viewModel.removeEmoji(epoch, spaceId, item.emoji.id); confirming = null } }
        }
    }
}
