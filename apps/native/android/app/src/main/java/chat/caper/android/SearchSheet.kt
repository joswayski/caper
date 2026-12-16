package chat.caper.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import chat.caper.android.data.SearchHit
import chat.caper.android.data.SearchQuery
import chat.caper.android.data.SearchScope
import chat.caper.android.data.SearchSort
import chat.caper.android.model.AppUiState
import chat.caper.android.ui.Border
import chat.caper.android.ui.ControlShape
import chat.caper.android.ui.ErrorText
import chat.caper.android.ui.ItemShape
import chat.caper.android.ui.MessageText
import chat.caper.android.ui.PillShape
import chat.caper.android.ui.SmallShape
import chat.caper.android.ui.SurfaceComposer
import chat.caper.android.ui.SurfaceConversation
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.TerracottaBorder
import chat.caper.android.ui.TerracottaBright
import chat.caper.android.ui.TerracottaLight
import chat.caper.android.ui.TerracottaWash
import chat.caper.android.ui.Text
import chat.caper.android.ui.TextMuted
import coil3.compose.AsyncImage
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private val HAS_FILTERS = listOf(
    "image" to "Image",
    "video" to "Video",
    "voice" to "Voice",
    "emoji" to "Emoji",
    "file" to "File",
    "link" to "Link",
    "pin" to "Pinned",
)

private val QUICK_TOKENS = listOf(
    "from:" to "from:",
    "in:#" to "in:#channel",
    "in:dms " to "in:dms",
    "has:image " to "has:image",
    "has:emoji " to "has:emoji",
    "has:voice " to "has:voice",
    "is:pinned " to "is:pinned",
)

@Composable
internal fun SearchDialog(
    state: AppUiState,
    viewModel: CaperViewModel,
    close: () -> Unit,
    opened: () -> Unit,
) {
    val currentSpace = if (state.selectedDirectId == null) state.selectedSpace?.space else null
    val currentChannelId = state.selectedDirectId ?: state.selectedChannel?.id
    var query by remember { mutableStateOf("") }
    var scope by remember { mutableStateOf(SearchScope.ALL) }
    var sort by remember { mutableStateOf(SearchSort.RELEVANT) }
    var sortTouched by remember { mutableStateOf(false) }
    var hasTags by remember { mutableStateOf<Set<String>>(emptySet()) }
    var hits by remember { mutableStateOf<List<SearchHit>>(emptyList()) }
    var hasMore by remember { mutableStateOf(false) }
    var nextOffset by remember { mutableStateOf<Int?>(null) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var scopeMenuOpen by remember { mutableStateOf(false) }
    var sortMenuOpen by remember { mutableStateOf(false) }
    val coroutineScope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current

    val effectiveSort = if (sortTouched) sort else if (query.isBlank()) SearchSort.NEWEST else SearchSort.RELEVANT

    LaunchedEffect(query, scope, currentSpace?.id, currentChannelId, hasTags, effectiveSort) {
        if (query.isBlank() && hasTags.isEmpty()) {
            hits = emptyList()
            hasMore = false
            nextOffset = null
            error = null
            loading = false
            return@LaunchedEffect
        }
        delay(220)
        loading = true
        error = null
        try {
            val page = viewModel.searchMessages(
                SearchQuery(
                    q = query,
                    scope = scope,
                    spaceId = if (scope == SearchScope.SPACE) currentSpace?.id else null,
                    preferSpaceId = if (scope == SearchScope.ALL) currentSpace?.id else null,
                    preferChannelId = if (scope == SearchScope.ALL) currentChannelId else null,
                    has = hasTags.toList(),
                    sort = effectiveSort,
                    limit = 25,
                    offset = 0,
                )
            )
            hits = page.results
            hasMore = page.hasMore
            nextOffset = page.nextOffset
        } catch (t: Throwable) {
            error = t.message ?: "Couldn’t run search. Try again."
        } finally {
            loading = false
        }
    }

    Dialog(
        onDismissRequest = close,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(SurfaceConversation)
                .statusBarsPadding()
                .imePadding(),
        ) {
            // Slack-clean top search bar: sleek input + Cancel.
            val fieldFocus = remember { FocusRequester() }
            LaunchedEffect(Unit) { runCatching { fieldFocus.requestFocus() } }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .height(42.dp)
                        .clip(ControlShape)
                        .background(SurfaceComposer)
                        .border(1.dp, Border, ControlShape)
                        .padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(
                        painterResource(R.drawable.lucide_search),
                        contentDescription = null,
                        tint = TextMuted,
                        modifier = Modifier.size(16.dp),
                    )
                    Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                        if (query.isEmpty()) {
                            Text(
                                "Search messages, photos, emoji…",
                                color = TextMuted,
                                fontSize = 15.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        BasicTextField(
                            value = query,
                            onValueChange = { query = it },
                            singleLine = true,
                            textStyle = TextStyle(color = Text, fontSize = 15.sp),
                            cursorBrush = SolidColor(TerracottaBright),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                            keyboardActions = KeyboardActions(onSearch = { keyboard?.hide() }),
                            modifier = Modifier.fillMaxWidth().focusRequester(fieldFocus),
                        )
                    }
                    if (query.isNotEmpty()) {
                        Box(
                            modifier = Modifier
                                .size(24.dp)
                                .clip(PillShape)
                                .clickable(role = Role.Button, onClickLabel = "Clear search") { query = "" },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                painterResource(R.drawable.lucide_x),
                                contentDescription = "Clear search",
                                tint = TextMuted,
                                modifier = Modifier.size(14.dp),
                            )
                        }
                    }
                }
                Text(
                    "Cancel",
                    color = Text,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier
                        .clip(ItemShape)
                        .clickable(role = Role.Button) { close() }
                        .padding(horizontal = 4.dp, vertical = 8.dp),
                )
            }

            // Single horizontal filter strip: Scope menu + Sort menu + quick has: pills.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 14.dp)
                    .padding(bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val scopeLabel = when (scope) {
                    SearchScope.ALL -> "Everywhere ▾"
                    SearchScope.SPACE -> currentSpace?.let { "Only in ${it.name} ▾" } ?: "This space ▾"
                    SearchScope.DIRECT -> "DMs ▾"
                }
                Box {
                    SearchPill(
                        label = scopeLabel,
                        active = scope != SearchScope.ALL,
                        onClick = { scopeMenuOpen = true },
                    )
                    DropdownMenu(
                        expanded = scopeMenuOpen,
                        onDismissRequest = { scopeMenuOpen = false },
                        containerColor = SurfaceRaised,
                    ) {
                        DropdownMenuItem(
                            text = { Text("Everywhere", color = if (scope == SearchScope.ALL) TerracottaLight else Text) },
                            onClick = { scope = SearchScope.ALL; scopeMenuOpen = false },
                        )
                        if (currentSpace != null) {
                            DropdownMenuItem(
                                text = {
                                    Text(
                                        "Only in ${currentSpace.name}",
                                        color = if (scope == SearchScope.SPACE) TerracottaLight else Text,
                                    )
                                },
                                onClick = { scope = SearchScope.SPACE; scopeMenuOpen = false },
                            )
                        }
                        DropdownMenuItem(
                            text = { Text("Direct messages", color = if (scope == SearchScope.DIRECT) TerracottaLight else Text) },
                            onClick = { scope = SearchScope.DIRECT; scopeMenuOpen = false },
                        )
                    }
                }

                val sortLabel = when (effectiveSort) {
                    SearchSort.RELEVANT -> "Relevant ▾"
                    SearchSort.NEWEST -> "Newest ▾"
                    SearchSort.OLDEST -> "Oldest ▾"
                }
                Box {
                    SearchPill(
                        label = sortLabel,
                        active = false,
                        onClick = { sortMenuOpen = true },
                    )
                    DropdownMenu(
                        expanded = sortMenuOpen,
                        onDismissRequest = { sortMenuOpen = false },
                        containerColor = SurfaceRaised,
                    ) {
                        listOf(
                            SearchSort.RELEVANT to "Relevant",
                            SearchSort.NEWEST to "Newest",
                            SearchSort.OLDEST to "Oldest",
                        ).forEach { (mode, label) ->
                            DropdownMenuItem(
                                text = { Text(label, color = if (effectiveSort == mode) TerracottaLight else Text) },
                                onClick = { sort = mode; sortTouched = true; sortMenuOpen = false },
                            )
                        }
                    }
                }

                Box(
                    modifier = Modifier
                        .padding(horizontal = 2.dp)
                        .width(1.dp)
                        .height(16.dp)
                        .background(Border),
                )

                HAS_FILTERS.forEach { (tag, label) ->
                    val active = tag in hasTags
                    SearchPill(
                        label = label,
                        active = active,
                        onClick = { hasTags = if (active) hasTags - tag else hasTags + tag },
                    )
                }
            }

            HorizontalDivider(thickness = 1.dp, color = Border)

            when {
                query.isBlank() && hasTags.isEmpty() -> {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 24.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            "Try a phrase, describe a photo (like “red car”), or tap a filter:",
                            color = TextMuted,
                            fontSize = 13.sp,
                        )
                        Spacer(Modifier.height(4.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            QUICK_TOKENS.forEach { (token, label) ->
                                SearchPill(
                                    label = label,
                                    active = false,
                                    onClick = {
                                        val sep = if (query.isNotEmpty() && !query.endsWith(" ")) " " else ""
                                        query = query + sep + token
                                    },
                                )
                            }
                        }
                    }
                }
                loading && hits.isEmpty() -> {
                    Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                        Text("Searching…", color = TextMuted, fontSize = 14.sp)
                    }
                }
                error != null -> {
                    Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
                        Text(error ?: "Couldn’t run search.", color = ErrorText, fontSize = 14.sp)
                    }
                }
                hits.isEmpty() -> {
                    Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                        Text("No matches.", color = TextMuted, fontSize = 14.sp)
                    }
                }
                else -> {
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(hits, key = { "${it.channelId}-${it.message.id}" }) { hit ->
                            SearchHitRow(
                                hit = hit,
                                currentSpaceId = currentSpace?.id,
                                onClick = {
                                    close()
                                    viewModel.openMessageLink("caper://m/${hit.channelId}/${hit.message.id}")
                                    opened()
                                },
                            )
                            HorizontalDivider(
                                thickness = 1.dp,
                                color = Border,
                                modifier = Modifier.padding(horizontal = 16.dp),
                            )
                        }
                        if (hasMore && nextOffset != null) {
                            item {
                                TextButton(
                                    onClick = {
                                        val offset = nextOffset ?: return@TextButton
                                        coroutineScope.launch {
                                            loading = true
                                            runCatching {
                                                viewModel.searchMessages(
                                                    SearchQuery(
                                                        q = query,
                                                        scope = scope,
                                                        spaceId = if (scope == SearchScope.SPACE) currentSpace?.id else null,
                                                        preferSpaceId = if (scope == SearchScope.ALL) currentSpace?.id else null,
                                                        preferChannelId = if (scope == SearchScope.ALL) currentChannelId else null,
                                                        has = hasTags.toList(),
                                                        sort = effectiveSort,
                                                        limit = 25,
                                                        offset = offset,
                                                    )
                                                )
                                            }.onSuccess { page ->
                                                hits = hits + page.results
                                                hasMore = page.hasMore
                                                nextOffset = page.nextOffset
                                            }.onFailure { err ->
                                                error = err.message ?: "Couldn’t load more results."
                                            }
                                            loading = false
                                        }
                                    },
                                    modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                                ) {
                                    Text(if (loading) "Loading…" else "Load more", color = TerracottaLight)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SearchPill(
    label: String,
    active: Boolean,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .clip(PillShape)
            .background(if (active) TerracottaWash else SurfaceComposer)
            .border(1.dp, if (active) TerracottaBorder else Border, PillShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 11.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (active) TerracottaLight else TextMuted,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
        )
    }
}

@Composable
private fun SearchHitRow(
    hit: SearchHit,
    currentSpaceId: String?,
    onClick: () -> Unit,
) {
    val context = LocalContext.current
    val (mainText, subtleFilename) = remember(hit) { hit.displayText() }
    val thumb = remember(hit) { hit.thumbnail() }
    val loc = remember(hit, currentSpaceId) { hit.locationLabel(currentSpaceId) }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                hit.message.author.name,
                color = Text,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                "in $loc",
                color = TextMuted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            hit.matchBadge?.let { badge ->
                Box(
                    modifier = Modifier
                        .clip(SmallShape)
                        .background(TerracottaWash)
                        .border(1.dp, TerracottaBorder, SmallShape)
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                ) {
                    Text(
                        badge,
                        color = TerracottaLight,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                }
            }
        }

        if (mainText.isNotEmpty()) {
            Text(
                mainText,
                color = MessageText,
                fontSize = 14.sp,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }

        if (thumb != null) {
            val w = if (thumb.isEmoji) 44.dp else 120.dp
            val h = if (thumb.isEmoji) 44.dp else 78.dp
            AsyncImage(
                model = thumb.url,
                contentDescription = subtleFilename ?: hit.matchBadge ?: "Search thumbnail",
                imageLoader = AttachmentImages.loader(context),
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size(width = w, height = h)
                    .clip(ItemShape)
                    .background(SurfaceComposer)
                    .border(1.dp, if (thumb.isMatched) TerracottaBright else Border, ItemShape),
            )
        }

        if (subtleFilename != null) {
            Text(
                subtleFilename,
                color = TextMuted,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
