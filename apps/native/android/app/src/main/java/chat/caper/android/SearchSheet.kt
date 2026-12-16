package chat.caper.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.SearchHit
import chat.caper.android.data.SearchQuery
import chat.caper.android.data.SearchScope
import chat.caper.android.data.SearchSort
import chat.caper.android.model.AppUiState
import chat.caper.android.ui.TextMuted
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private val HAS_FILTERS = listOf(
    "image" to "Image",
    "voice" to "Voice",
    "video" to "Video",
    "emoji" to "Emoji",
    "file" to "File",
    "link" to "Link",
    "pin" to "Pinned",
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SearchDialog(
    state: AppUiState,
    viewModel: CaperViewModel,
    close: () -> Unit,
    opened: () -> Unit,
) {
    val currentSpace = state.selectedSpace?.space
    val currentChannelId = state.selectedChannel?.id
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
    val coroutineScope = rememberCoroutineScope()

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
        delay(240)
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

    CaperDialog("Search", close) {
        val field = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            placeholder = { Text("Search everywhere — words, photos, emoji, in:dms") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().focusRequester(field),
        )

        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (currentSpace != null) {
                FilterChip(
                    selected = scope == SearchScope.SPACE,
                    onClick = { scope = if (scope == SearchScope.SPACE) SearchScope.ALL else SearchScope.SPACE },
                    label = { Text("Only in ${currentSpace.name}", maxLines = 1) },
                )
            }
            FilterChip(
                selected = scope == SearchScope.DIRECT,
                onClick = { scope = if (scope == SearchScope.DIRECT) SearchScope.ALL else SearchScope.DIRECT },
                label = { Text("DMs") },
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            listOf(
                SearchSort.RELEVANT to "Relevant",
                SearchSort.NEWEST to "Newest",
                SearchSort.OLDEST to "Oldest",
            ).forEach { (mode, label) ->
                FilterChip(
                    selected = effectiveSort == mode,
                    onClick = { sort = mode; sortTouched = true },
                    label = { Text(label) },
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            HAS_FILTERS.forEach { (tag, label) ->
                val active = tag in hasTags
                FilterChip(
                    selected = active,
                    onClick = { hasTags = if (active) hasTags - tag else hasTags + tag },
                    label = { Text(label) },
                )
            }
        }

        when {
            query.isBlank() && hasTags.isEmpty() ->
                Text("Search messages, photos, voice notes, and files.", color = TextMuted, fontSize = 13.sp)
            loading && hits.isEmpty() ->
                Text("Searching…", color = TextMuted, fontSize = 13.sp)
            error != null ->
                Text(error ?: "Couldn’t run search.", color = MaterialTheme.colorScheme.error, fontSize = 13.sp)
            hits.isEmpty() ->
                Text("No matches.", color = TextMuted, fontSize = 13.sp)
            else -> {
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 400.dp)) {
                    items(hits, key = { "${it.channelId}-${it.message.id}" }) { hit ->
                        val meta = buildString {
                            append(hit.message.author.name)
                            append(" in ")
                            append(hit.locationLabel(currentSpace?.id))
                            hit.matchBadge?.let { append(" · "); append(it) }
                        }
                        val snippet = hit.snippet?.takeIf { it.isNotBlank() } ?: hit.message.content.text
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(MaterialTheme.shapes.small)
                                .background(Color.Transparent)
                                .clickable(role = Role.Button) {
                                    close()
                                    viewModel.openMessageLink("caper://m/${hit.channelId}/${hit.message.id}")
                                    opened()
                                }
                                .padding(horizontal = 8.dp, vertical = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            Text(meta, color = TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (snippet.isNotBlank()) {
                                Text(snippet, fontSize = 13.sp, fontWeight = FontWeight.Normal, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            }
                        }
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
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text(if (loading) "Loading…" else "Load more")
                            }
                        }
                    }
                }
            }
        }
    }
}
