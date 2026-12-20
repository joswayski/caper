package chat.caper.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import chat.caper.android.data.SEARCH_HAS_OPTIONS
import chat.caper.android.data.SearchFilters
import chat.caper.android.data.SearchHistoryItem
import chat.caper.android.data.SearchHit
import chat.caper.android.data.SearchQuery
import chat.caper.android.data.SearchScope
import chat.caper.android.data.SearchSort
import chat.caper.android.data.formatInFilterToken
import chat.caper.android.data.formatSearchHitDate
import chat.caper.android.data.getSearchSuggestions
import chat.caper.android.data.isoDateDaysAgo
import chat.caper.android.model.AppUiState
import chat.caper.android.ui.Action
import chat.caper.android.ui.Border
import chat.caper.android.ui.CaperThemeStore
import chat.caper.android.ui.ControlShape
import chat.caper.android.ui.ErrorText
import chat.caper.android.ui.ItemShape
import chat.caper.android.ui.MessageText
import chat.caper.android.ui.OnAction
import chat.caper.android.ui.PillShape
import chat.caper.android.ui.SmallShape
import chat.caper.android.ui.Surface
import chat.caper.android.ui.SurfaceComposer
import chat.caper.android.ui.SurfaceConversation
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.SurfaceSidebar
import chat.caper.android.ui.Terracotta
import chat.caper.android.ui.TerracottaBorder
import chat.caper.android.ui.TerracottaBright
import chat.caper.android.ui.TerracottaLight
import chat.caper.android.ui.TerracottaWash
import chat.caper.android.ui.Text
import chat.caper.android.ui.TextMuted
import chat.caper.android.ui.neutralTextButtonColors
import coil3.compose.AsyncImage
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

private enum class ScopePreset { ALL, SPACE, CHANNEL, CURRENT_DM, DIRECT }

@Composable
internal fun SearchDialog(
    state: AppUiState,
    viewModel: CaperViewModel,
    close: () -> Unit,
    opened: () -> Unit,
) {
    val currentSpace = if (state.selectedDirectId == null) state.selectedSpace?.space else null
    val currentChannel = if (state.selectedDirectId == null) state.selectedChannel else null
    val currentDirect = state.selectedDirect
    val currentDirectLabel = currentDirect?.let { it.group?.title ?: it.peer?.displayName ?: it.title }
    val currentDirectToken = currentDirect?.let { dm -> dm.peer?.username?.let { "@$it" } ?: currentDirectLabel }
    val currentChannelId = state.selectedDirectId ?: state.selectedChannel?.id

    val members = remember(state.selectedSpace) {
        state.selectedSpace?.members?.map { it.username to it.displayName }.orEmpty()
    }
    val channels = remember(state.selectedSpace) {
        state.selectedSpace?.channels?.map { it.name }.orEmpty()
    }
    val directs = remember(state.directConversations) {
        state.directConversations.mapNotNull { dm ->
            val label = dm.group?.title ?: dm.peer?.displayName ?: return@mapNotNull null
            Triple(dm.id, label, dm.peer?.username)
        }
    }

    var query by remember { mutableStateOf("") }
    var scope by remember { mutableStateOf(SearchScope.ALL) }
    var sort by remember { mutableStateOf(SearchSort.RELEVANT) }
    var sortTouched by remember { mutableStateOf(false) }
    var filters by remember { mutableStateOf(SearchFilters()) }
    var draftFilters by remember { mutableStateOf(SearchFilters()) }
    var filtersOpen by remember { mutableStateOf(false) }
    var typeaheadDismissed by remember { mutableStateOf(false) }
    var scopeMenuOpen by remember { mutableStateOf(false) }

    var history by remember { mutableStateOf<List<SearchHistoryItem>>(emptyList()) }
    var hits by remember { mutableStateOf<List<SearchHit>>(emptyList()) }
    var hasMore by remember { mutableStateOf(false) }
    var nextOffset by remember { mutableStateOf<Int?>(null) }
    var didYouMean by remember { mutableStateOf<chat.caper.android.data.SearchDidYouMean?>(null) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val coroutineScope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current

    val effectiveSort = if (sortTouched) sort else if (query.isBlank()) SearchSort.NEWEST else SearchSort.RELEVANT
    val hasCriteria = query.isNotBlank() || !filters.isEmpty

    val activePreset = when {
        currentChannel != null && currentChannel.name in filters.inChannels -> ScopePreset.CHANNEL
        currentDirectToken != null && currentDirectToken in filters.inChannels -> ScopePreset.CURRENT_DM
        scope == SearchScope.SPACE && currentSpace != null -> ScopePreset.SPACE
        scope == SearchScope.DIRECT -> ScopePreset.DIRECT
        else -> ScopePreset.ALL
    }

    val scopeTriggerLabel = when (activePreset) {
        ScopePreset.CHANNEL -> "#${currentChannel?.name}"
        ScopePreset.CURRENT_DM -> currentDirectLabel ?: "Direct messages"
        ScopePreset.SPACE -> currentSpace?.name ?: "This space"
        ScopePreset.DIRECT -> "Direct messages"
        ScopePreset.ALL -> "Everywhere"
    }

    val suggestionGroup = remember(query, typeaheadDismissed, filtersOpen, members, channels, directs) {
        if (typeaheadDismissed || filtersOpen) null
        else getSearchSuggestions(
            query = query,
            members = members,
            channels = channels,
            directs = directs,
            currentChannelName = currentChannel?.name,
            currentDirectId = currentDirect?.id,
        )
    }

    fun selectScopePreset(preset: ScopePreset) {
        val quick = setOfNotNull(currentChannel?.name, currentDirectToken)
        val stripped = filters.inChannels.filterNot { it in quick }
        when (preset) {
            ScopePreset.ALL -> {
                scope = SearchScope.ALL
                filters = filters.copy(inChannels = stripped)
            }
            ScopePreset.SPACE -> if (currentSpace != null) {
                scope = SearchScope.SPACE
                filters = filters.copy(inChannels = stripped)
            }
            ScopePreset.CHANNEL -> if (currentChannel != null) {
                scope = if (currentSpace != null) SearchScope.SPACE else SearchScope.ALL
                filters = filters.copy(inChannels = stripped + currentChannel.name)
            }
            ScopePreset.CURRENT_DM -> if (currentDirectToken != null) {
                scope = SearchScope.DIRECT
                filters = filters.copy(inChannels = stripped + currentDirectToken)
            }
            ScopePreset.DIRECT -> {
                scope = SearchScope.DIRECT
                filters = filters.copy(inChannels = stripped)
            }
        }
        draftFilters = filters
        scopeMenuOpen = false
    }

    fun buildQuery(offset: Int = 0) = SearchQuery(
        q = query,
        scope = scope,
        spaceId = if (scope == SearchScope.SPACE) currentSpace?.id else null,
        preferSpaceId = if (scope == SearchScope.ALL) currentSpace?.id else null,
        preferChannelId = if (scope == SearchScope.ALL) currentChannelId else null,
        from = filters.from,
        inChannels = filters.inChannels,
        mentions = filters.mentions,
        has = filters.has,
        authorType = filters.authorType.ifEmpty { null },
        pinned = filters.pinnedBool,
        after = filters.after.ifEmpty { null },
        before = filters.before.ifEmpty { null },
        sort = effectiveSort,
        limit = 25,
        offset = offset,
    )

    fun persistHistory() {
        val q = query.trim()
        if (q.length < 2 && filters.isEmpty) return
        val sc = scope
        val sid = if (sc == SearchScope.SPACE) currentSpace?.id else null
        val f = filters
        val so = effectiveSort
        coroutineScope.launch {
            viewModel.recordSearchHistory(sc, sid, q, f, so)?.let { saved ->
                history = (listOf(saved) + history.filterNot { it.id == saved.id }).take(12)
            }
        }
    }

    LaunchedEffect(scope, currentSpace?.id) {
        history = viewModel.searchHistory(scope, if (scope == SearchScope.SPACE) currentSpace?.id else null)
    }

    LaunchedEffect(query, scope, currentSpace?.id, currentChannelId, filters, effectiveSort) {
        if (!hasCriteria) {
            hits = emptyList()
            hasMore = false
            nextOffset = null
            didYouMean = null
            error = null
            loading = false
            return@LaunchedEffect
        }
        loading = true
        error = null
        delay(220)
        try {
            val page = viewModel.searchMessages(buildQuery(0))
            hits = page.results
            hasMore = page.hasMore
            nextOffset = page.nextOffset
            didYouMean = page.didYouMean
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
            // 1. Header bar: [Search input + clear] [Filters (count)] [Cancel]
            val fieldFocus = remember { FocusRequester() }
            LaunchedEffect(Unit) { runCatching { fieldFocus.requestFocus() } }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(SurfaceRaised)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .height(40.dp)
                        .clip(ControlShape)
                        .background(SurfaceComposer)
                        .border(1.dp, TerracottaBright, ControlShape)
                        .padding(horizontal = 10.dp),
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
                            val hintText = when {
                                scope == SearchScope.SPACE && currentSpace != null ->
                                    "Search ${currentSpace.name} — try from:(alice OR bob), -has:emoji"
                                scope == SearchScope.DIRECT ->
                                    "Search direct messages — words, photos, videos, voice notes, files"
                                else ->
                                    "Search everywhere — try from:, in:, has:video, OR, -exclude"
                            }
                            Text(
                                hintText,
                                color = TextMuted,
                                fontSize = 14.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        BasicTextField(
                            value = query,
                            onValueChange = {
                                query = it
                                typeaheadDismissed = false
                            },
                            singleLine = true,
                            textStyle = TextStyle(color = Text, fontSize = 15.sp),
                            cursorBrush = SolidColor(TerracottaBright),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                            keyboardActions = KeyboardActions(onSearch = { keyboard?.hide(); persistHistory() }),
                            modifier = Modifier.fillMaxWidth().focusRequester(fieldFocus),
                        )
                    }
                    if (query.isNotEmpty()) {
                        Box(
                            modifier = Modifier
                                .size(24.dp)
                                .clip(PillShape)
                                .clickable(role = Role.Button, onClickLabel = "Clear search") {
                                    query = ""
                                    typeaheadDismissed = false
                                },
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

                // Filters toggle button with active count badge
                val filterActive = filtersOpen || filters.activeCount > 0
                Row(
                    modifier = Modifier
                        .height(40.dp)
                        .clip(ControlShape)
                        .background(if (filterActive) TerracottaWash else SurfaceComposer)
                        .border(1.dp, if (filterActive) TerracottaBorder else Border, ControlShape)
                        .clickable(role = Role.Button) {
                            if (!filtersOpen) draftFilters = filters
                            filtersOpen = !filtersOpen
                        }
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    Text(
                        "Filters",
                        color = if (filterActive) TerracottaLight else Text,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    if (filters.activeCount > 0) {
                        Box(
                            modifier = Modifier
                                .clip(PillShape)
                                .background(Terracotta)
                                .padding(horizontal = 6.dp, vertical = 1.dp),
                        ) {
                            Text(
                                filters.activeCount.toString(),
                                color = Text,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                        }
                    }
                }

                Text(
                    "Cancel",
                    color = Text,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier
                        .clip(ItemShape)
                        .clickable(role = Role.Button) { close() }
                        .padding(horizontal = 4.dp, vertical = 8.dp),
                )
            }
            HorizontalDivider(thickness = 1.dp, color = Border)

            // Inline Typeahead Suggestions (animated)
            AnimatedVisibility(
                visible = suggestionGroup != null,
                enter = fadeIn(tween(140, easing = FastOutSlowInEasing)) + expandVertically(tween(140, easing = FastOutSlowInEasing)),
                exit = fadeOut(tween(80)) + shrinkVertically(tween(80)),
            ) {
                suggestionGroup?.let { group ->
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(SurfaceRaised)
                            .padding(horizontal = 12.dp, vertical = 6.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(group.heading, color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                        group.items.take(6).forEach { item ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(ItemShape)
                                    .clickable {
                                        val before = query.substring(0, group.tokenStart)
                                        val after = query.substring(group.tokenEnd)
                                        query = before + item.insertText + after
                                    }
                                    .padding(horizontal = 8.dp, vertical = 7.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(item.label, color = Text, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                item.detail?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
                            }
                        }
                    }
                    HorizontalDivider(thickness = 1.dp, color = Border)
                }
            }

            didYouMean?.let { suggestion ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(SurfaceSidebar)
                        .padding(horizontal = 14.dp, vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("Did you mean", color = TextMuted, fontSize = 12.sp)
                    Box(
                        modifier = Modifier
                            .clip(ControlShape)
                            .background(TerracottaWash)
                            .border(1.dp, TerracottaBorder, ControlShape)
                            .clickable(role = Role.Button) {
                                query = suggestion.query
                                didYouMean = null
                            }
                            .padding(horizontal = 8.dp, vertical = 3.dp),
                    ) {
                        Text(
                            suggestion.displayLabel,
                            color = TerracottaLight,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    Text("?", color = TextMuted, fontSize = 12.sp)
                }
                HorizontalDivider(thickness = 1.dp, color = Border)
            }

            // 2. Controls Row: Scope dropdown on left + Segmented Sort on right
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(Surface)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Box {
                    Row(
                        modifier = Modifier
                            .height(30.dp)
                            .clip(ControlShape)
                            .background(if (activePreset != ScopePreset.ALL) TerracottaWash else SurfaceSidebar)
                            .border(1.dp, if (activePreset != ScopePreset.ALL) TerracottaBorder else Border, ControlShape)
                            .clickable(role = Role.Button) { scopeMenuOpen = true }
                            .padding(horizontal = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        val scopeIcon = when (activePreset) {
                            ScopePreset.CHANNEL -> R.drawable.lucide_hash
                            ScopePreset.DIRECT, ScopePreset.CURRENT_DM -> R.drawable.lucide_message_circle
                            else -> R.drawable.lucide_search
                        }
                        Icon(
                            painterResource(scopeIcon),
                            contentDescription = null,
                            tint = if (activePreset != ScopePreset.ALL) TerracottaLight else TextMuted,
                            modifier = Modifier.size(13.dp),
                        )
                        Text(
                            scopeTriggerLabel,
                            color = if (activePreset != ScopePreset.ALL) TerracottaLight else Text,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                        )
                        Icon(
                            painterResource(R.drawable.lucide_chevron_down),
                            contentDescription = null,
                            tint = if (activePreset != ScopePreset.ALL) TerracottaLight else TextMuted,
                            modifier = Modifier.size(13.dp),
                        )
                    }
                    DropdownMenu(
                        expanded = scopeMenuOpen,
                        onDismissRequest = { scopeMenuOpen = false },
                        containerColor = SurfaceRaised,
                    ) {
                        val allSub = currentSpace?.let { "${it.name} ranked first" }
                            ?: currentDirectLabel?.let { "$it ranked first" }
                            ?: "All spaces & DMs"
                        ScopeMenuItem("Everywhere", allSub, activePreset == ScopePreset.ALL) {
                            selectScopePreset(ScopePreset.ALL)
                        }
                        if (currentSpace != null) {
                            ScopeMenuItem(currentSpace.name, "Only this space", activePreset == ScopePreset.SPACE) {
                                selectScopePreset(ScopePreset.SPACE)
                            }
                        }
                        if (currentChannel != null) {
                            ScopeMenuItem("#${currentChannel.name}", "Only this channel", activePreset == ScopePreset.CHANNEL) {
                                selectScopePreset(ScopePreset.CHANNEL)
                            }
                        }
                        if (currentDirectLabel != null) {
                            ScopeMenuItem(currentDirectLabel, "Only this DM", activePreset == ScopePreset.CURRENT_DM) {
                                selectScopePreset(ScopePreset.CURRENT_DM)
                            }
                        }
                        ScopeMenuItem("Direct messages", "All 1:1 and group DMs", activePreset == ScopePreset.DIRECT) {
                            selectScopePreset(ScopePreset.DIRECT)
                        }
                    }
                }

                // Segmented Sort Control
                Row(
                    modifier = Modifier
                        .clip(ControlShape)
                        .background(SurfaceSidebar)
                        .border(1.dp, Border, ControlShape)
                        .padding(2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    listOf(
                        SearchSort.RELEVANT to "Relevant",
                        SearchSort.NEWEST to "Newest",
                        SearchSort.OLDEST to "Oldest",
                    ).forEach { (mode, label) ->
                        val active = effectiveSort == mode
                        Box(
                            modifier = Modifier
                                .clip(ItemShape)
                                .background(if (active) SurfaceRaised else SurfaceSidebar)
                                .clickable(role = Role.Button) {
                                    sort = mode
                                    sortTouched = true
                                }
                                .padding(horizontal = 9.dp, vertical = 4.dp),
                        ) {
                            Text(
                                label,
                                color = if (active) Text else TextMuted,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                            )
                        }
                    }
                }
            }
            HorizontalDivider(thickness = 1.dp, color = Border)

            // 3. Active Filter Chips bar
            if (filters.activeCount > 0 && !filtersOpen) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 12.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    filters.describeTokens().forEach { token ->
                        SearchPill(label = "$token ×", active = true) {
                            filters = removeTokenFromFilters(filters, token)
                            draftFilters = filters
                        }
                    }
                    Text(
                        "Clear all",
                        color = TextMuted,
                        fontSize = 12.sp,
                        modifier = Modifier
                            .clip(ItemShape)
                            .clickable {
                                filters = SearchFilters()
                                draftFilters = SearchFilters()
                            }
                            .padding(horizontal = 6.dp, vertical = 4.dp),
                    )
                }
                HorizontalDivider(thickness = 1.dp, color = Border)
            }

            // 4. Collapsible Filters Panel (animated)
            AnimatedVisibility(
                visible = filtersOpen,
                enter = fadeIn(tween(160, easing = FastOutSlowInEasing)) + expandVertically(tween(180, easing = FastOutSlowInEasing)),
                exit = fadeOut(tween(100)) + shrinkVertically(tween(120)),
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 360.dp)
                        .background(SurfaceSidebar)
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    if (members.isNotEmpty()) {
                        Text("From", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        Row(
                            modifier = Modifier.horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            members.take(10).forEach { (u, _) ->
                                val active = u in draftFilters.from
                                SearchPill(label = "@$u", active = active) {
                                    draftFilters = if (active) draftFilters.copy(from = draftFilters.from - u) else draftFilters.addFrom(u)
                                }
                            }
                        }
                    }

                    if (channels.isNotEmpty() || directs.isNotEmpty()) {
                        Text("In", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        Row(
                            modifier = Modifier.horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            channels.take(8).forEach { ch ->
                                val active = ch in draftFilters.inChannels
                                SearchPill(label = "#$ch", active = active) {
                                    draftFilters = if (active) draftFilters.copy(inChannels = draftFilters.inChannels - ch) else draftFilters.addIn(ch)
                                }
                            }
                            if (directs.isNotEmpty()) {
                                val active = "dms" in draftFilters.inChannels
                                SearchPill(label = "All DMs", active = active) {
                                    draftFilters = if (active) draftFilters.copy(inChannels = draftFilters.inChannels - "dms") else draftFilters.addIn("dms")
                                }
                            }
                        }
                    }

                    Text("Has", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        SEARCH_HAS_OPTIONS.forEach { opt ->
                            SearchPill(label = opt.label, active = opt.value in draftFilters.has) {
                                draftFilters = draftFilters.toggleHas(opt.value)
                            }
                        }
                    }

                    Text("Date", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SearchDatePill("After", draftFilters.after) { draftFilters = draftFilters.copy(after = it) }
                        SearchDatePill("Before", draftFilters.before) { draftFilters = draftFilters.copy(before = it) }
                    }
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val d7 = isoDateDaysAgo(7)
                        val d30 = isoDateDaysAgo(30)
                        SearchPill(label = "Last 7 days", active = draftFilters.after == d7) {
                            draftFilters = draftFilters.copy(after = d7, before = "")
                        }
                        SearchPill(label = "Last 30 days", active = draftFilters.after == d30) {
                            draftFilters = draftFilters.copy(after = d30, before = "")
                        }
                        if (draftFilters.after.isNotEmpty() || draftFilters.before.isNotEmpty()) {
                            SearchPill(label = "Clear dates", active = false) {
                                draftFilters = draftFilters.copy(after = "", before = "")
                            }
                        }
                    }

                    Text("Author Type", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("" to "Any", "user" to "Member", "guest" to "Guest", "bot" to "Bot").forEach { (v, lbl) ->
                            SearchPill(label = lbl, active = draftFilters.authorType == v) {
                                draftFilters = draftFilters.copy(authorType = v)
                            }
                        }
                    }

                    Text("Pinned", color = Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("" to "Any", "true" to "Pinned", "false" to "Not pinned").forEach { (v, lbl) ->
                            SearchPill(label = lbl, active = draftFilters.pinned == v) {
                                draftFilters = draftFilters.copy(pinned = v)
                            }
                        }
                    }

                    HorizontalDivider(thickness = 1.dp, color = Border)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            "Clear Filters",
                            color = TextMuted,
                            fontSize = 13.sp,
                            modifier = Modifier
                                .clip(ItemShape)
                                .clickable {
                                    draftFilters = SearchFilters()
                                    filters = SearchFilters()
                                }
                                .padding(horizontal = 6.dp, vertical = 6.dp),
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Box(
                                modifier = Modifier
                                    .clip(ControlShape)
                                    .background(SurfaceRaised)
                                    .border(1.dp, Border, ControlShape)
                                    .clickable { filtersOpen = false }
                                    .padding(horizontal = 12.dp, vertical = 7.dp),
                            ) {
                                Text("Cancel", color = Text, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                            }
                            Box(
                                modifier = Modifier
                                    .clip(ControlShape)
                                    .background(Action)
                                    .clickable {
                                        filters = draftFilters
                                        filtersOpen = false
                                        persistHistory()
                                    }
                                    .padding(horizontal = 14.dp, vertical = 7.dp),
                            ) {
                                Text("Apply Filters", color = OnAction, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                            }
                        }
                    }
                }
                HorizontalDivider(thickness = 1.dp, color = Border)
            }

            // 5. Body: Empty State (Recent searches + Quick tips) OR Results
            when {
                !hasCriteria -> {
                    Column(
                        modifier = Modifier
                            .fillMaxSize()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        if (history.isNotEmpty()) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text("Recent searches", color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "Clear",
                                    color = TextMuted,
                                    fontSize = 12.sp,
                                    modifier = Modifier
                                        .clip(ItemShape)
                                        .clickable {
                                            val sid = if (scope == SearchScope.SPACE) currentSpace?.id else null
                                            history = emptyList()
                                            coroutineScope.launch { viewModel.clearSearchHistory(sid) }
                                        }
                                        .padding(horizontal = 6.dp, vertical = 2.dp),
                                )
                            }
                            history.take(8).forEach { item ->
                                val tokens = item.filters.describeTokens()
                                val mainTxt = item.query.ifEmpty { tokens.joinToString(" ") }
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(ItemShape)
                                        .clickable {
                                            scope = if (item.scope == "space" && currentSpace == null) SearchScope.ALL else SearchScope.fromWire(item.scope)
                                            filters = item.filters
                                            draftFilters = item.filters
                                            SearchSort.fromWire(item.sort)?.let { sort = it; sortTouched = true }
                                            filtersOpen = false
                                            typeaheadDismissed = true
                                            query = item.query
                                        }
                                        .padding(horizontal = 6.dp, vertical = 7.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Icon(
                                        painterResource(R.drawable.lucide_clock),
                                        contentDescription = null,
                                        tint = TextMuted,
                                        modifier = Modifier.size(14.dp),
                                    )
                                    Text(
                                        mainTxt,
                                        color = Text,
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    if (item.query.isNotEmpty() && tokens.isNotEmpty()) {
                                        Text(
                                            tokens.joinToString(" "),
                                            color = TerracottaLight,
                                            fontSize = 11.sp,
                                            maxLines = 1,
                                        )
                                    }
                                    Box(
                                        modifier = Modifier
                                            .size(24.dp)
                                            .clip(ItemShape)
                                            .clickable(role = Role.Button, onClickLabel = "Remove recent search") {
                                                history = history.filterNot { it.id == item.id }
                                                coroutineScope.launch { viewModel.deleteSearchHistoryItem(item.id) }
                                            },
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Icon(
                                            painterResource(R.drawable.lucide_x),
                                            contentDescription = "Remove",
                                            tint = TextMuted,
                                            modifier = Modifier.size(13.dp),
                                        )
                                    }
                                }
                            }
                            HorizontalDivider(thickness = 1.dp, color = Border)
                        }

                        Column(
                            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(
                                "Search messages, photos, videos, voice notes, and emoji",
                                color = Text,
                                fontSize = 15.sp,
                                fontWeight = FontWeight.SemiBold,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                "Try a phrase, describe a photo or emoji (like “red car”), or tap a filter:",
                                color = TextMuted,
                                fontSize = 13.sp,
                                textAlign = TextAlign.Center,
                            )
                            Spacer(Modifier.height(6.dp))
                            val chTip = currentChannel?.let { "in:#${it.name} " to "in:#${it.name}" } ?: ("in:" to "in:")
                            val tips = listOf(
                                "from:" to "from:",
                                chTip,
                                "in:dms " to "in:dms",
                                "has:image " to "has:image",
                                "has:emoji " to "has:emoji",
                                "has:voice " to "has:voice",
                                "is:pinned " to "is:pinned",
                            )
                            Row(
                                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                tips.forEach { (token, label) ->
                                    SearchPill(label = label, active = false) {
                                        val sep = if (query.isNotEmpty() && !query.endsWith(" ")) " " else ""
                                        query = query + sep + token
                                        typeaheadDismissed = false
                                    }
                                }
                            }
                        }
                    }
                }
                loading && hits.isEmpty() -> {
                    Row(
                        Modifier.fillMaxWidth().padding(32.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(16.dp),
                            strokeWidth = 2.dp,
                            color = TextMuted,
                        )
                        Text("Searching…", color = TextMuted, fontSize = 14.sp)
                    }
                }
                error != null -> {
                    Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
                        Text(error ?: "Couldn’t run search.", color = ErrorText, fontSize = 14.sp)
                    }
                }
                hits.isEmpty() -> {
                    Column(
                        Modifier.fillMaxWidth().padding(32.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text("No matches", color = Text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                        Text(
                            if (activePreset != ScopePreset.ALL)
                                "Try different words, switch scope back to Everywhere, or clear a filter."
                            else "Try different words or clear a filter.",
                            color = TextMuted,
                            fontSize = 13.sp,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
                else -> {
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(hits, key = { "${it.channelId}-${it.message.id}" }) { hit ->
                            SearchHitRow(
                                hit = hit,
                                currentSpaceId = if (scope == SearchScope.SPACE) currentSpace?.id else null,
                                onClick = {
                                    persistHistory()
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
                                            runCatching { viewModel.searchMessages(buildQuery(offset)) }
                                                .onSuccess { page ->
                                                    hits = hits + page.results
                                                    hasMore = page.hasMore
                                                    nextOffset = page.nextOffset
                                                }
                                                .onFailure { err ->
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
private fun ScopeMenuItem(
    title: String,
    subtitle: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    DropdownMenuItem(
        text = {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(title, color = if (selected) TerracottaLight else Text, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                    Text(subtitle, color = TextMuted, fontSize = 11.sp)
                }
                if (selected) {
                    Icon(
                        painterResource(R.drawable.lucide_check),
                        contentDescription = null,
                        tint = TerracottaBright,
                        modifier = Modifier.size(14.dp),
                    )
                }
            }
        },
        onClick = onClick,
    )
}

private fun removeTokenFromFilters(filters: SearchFilters, token: String): SearchFilters = when {
    token.startsWith("from:@") -> filters.copy(from = filters.from - token.removePrefix("from:@"))
    token.startsWith("mentions:@") -> filters.copy(mentions = filters.mentions - token.removePrefix("mentions:@"))
    token.startsWith("has:") -> filters.copy(has = filters.has - token.removePrefix("has:"))
    token.startsWith("in:") -> filters.copy(inChannels = filters.inChannels.filterNot { formatInFilterToken(it) == token })
    token.startsWith("after:") -> filters.copy(after = "")
    token.startsWith("before:") -> filters.copy(before = "")
    token.startsWith("author:") -> filters.copy(authorType = "")
    token == "is:pinned" || token == "pinned:false" -> filters.copy(pinned = "")
    else -> filters
}

/** "After" or "Before" and its date, as web's date fields: opens a calendar for any day. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SearchDatePill(label: String, value: String, pick: (String) -> Unit) {
    var picking by remember { mutableStateOf(false) }
    SearchPill(label = if (value.isEmpty()) label else "$label $value", active = value.isNotEmpty()) { picking = true }
    if (!picking) return
    val chosen = runCatching { LocalDate.parse(value) }.getOrNull()
    val state = rememberDatePickerState(initialSelectedDateMillis = chosen?.atStartOfDay(ZoneOffset.UTC)?.toInstant()?.toEpochMilli())
    val accent = CaperThemeStore.active.accentBright
    val colors = DatePickerDefaults.colors(todayContentColor = accent, todayDateBorderColor = accent)
    DatePickerDialog({ picking = false }, colors = colors, confirmButton = {
        TextButton({
            state.selectedDateMillis?.let { pick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()) }
            picking = false
        }, colors = neutralTextButtonColors()) { Text("OK") }
    }, dismissButton = { TextButton({ picking = false }, colors = neutralTextButtonColors()) { Text("Cancel") } }) {
        DatePicker(state, colors = colors)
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
            .clip(ItemShape)
            .background(if (active) TerracottaWash else SurfaceRaised)
            .border(1.dp, if (active) TerracottaBorder else Border, ItemShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (active) TerracottaLight else TextMuted,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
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
    val date = remember(hit) { formatSearchHitDate(hit.message.createdAt) }
    val fileAttachments = remember(hit) {
        hit.message.content.attachments.filter { it.kind == "file" || it.kind == "audio" }.take(3)
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier.weight(1f),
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
            if (date.isNotEmpty()) {
                Text(date, color = TextMuted, fontSize = 11.sp, maxLines = 1)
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
            val w = if (thumb.isEmoji) 44.dp else 84.dp
            val h = if (thumb.isEmoji) 44.dp else 64.dp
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

        if (fileAttachments.isNotEmpty()) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                fileAttachments.forEach { att ->
                    Row(
                        modifier = Modifier
                            .clip(ItemShape)
                            .background(SurfaceSidebar)
                            .border(1.dp, Border, ItemShape)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Icon(
                            painterResource(if (att.voice) R.drawable.lucide_mic else R.drawable.lucide_file_text),
                            contentDescription = null,
                            tint = TextMuted,
                            modifier = Modifier.size(12.dp),
                        )
                        Text(
                            if (att.voice) "Voice message" else att.name,
                            color = TextMuted,
                            fontSize = 12.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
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
