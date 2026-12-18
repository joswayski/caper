package chat.caper.android

import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.BorderStroke
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.model.UnreadChannel
import chat.caper.android.ui.Border
import chat.caper.android.ui.ControlShape
import chat.caper.android.ui.ItemShape
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.TerracottaBorder
import chat.caper.android.ui.TextMuted
import chat.caper.android.ui.primaryButtonColors

/**
 * Web's "3 unread messages" banner over the top of a channel's list: shown while the visit's first unread message
 * (the one under "New messages") is wholly above the viewport, or still in older history that has not loaded. Its
 * button jumps to the divider ([target], the divider's message index) or loads the next older page; "Mark as read"
 * drops the divider and marks the conversation read. Either dismisses it for [key], until a different divider.
 */
internal data class UnreadBanner(val key: String, val target: Int?, val count: Int, val loading: Boolean) {
    val text: String get() = when (count) {
        0 -> "Unread messages"
        1 -> "1 unread message"
        else -> "$count unread messages"
    }
    val button: String get() = when {
        target != null -> "Jump to unread"
        loading -> "Loading…"
        else -> "Load unread"
    }
    /** Not while an older page loads. */
    val enabled: Boolean get() = target != null || !loading
}

/**
 * The banner, as web's: [dividerId] is the message "New messages" sits above, at [dividerIndex] of the list's [rows]
 * messages (-1 while it is not loaded); [above] whether its row is wholly above the viewport; [entry] the visit's
 * unread snapshot; [dismissed] the key the reader dismissed.
 */
internal fun unreadBanner(
    dividerId: String?, dividerIndex: Int, rows: Int, above: Boolean, entry: UnreadChannel?,
    hasMore: Boolean, loadingOlder: Boolean, dismissed: String?,
): UnreadBanner? {
    val read = entry?.readSeq?.toBigIntegerOrNull()
    val last = entry?.lastSeq?.toBigIntegerOrNull()
    val older = dividerIndex < 0 && entry != null && hasMore &&
        ((entry.unreadCount ?: 0) > 0 || (read != null && last != null && last > read))
    val key = dividerId ?: (if (older) "older:${entry?.readSeq}" else null) ?: return null
    if (key == dismissed) return null
    if (!(dividerIndex >= 0 && above) && !older) return null
    val count = if (dividerIndex >= 0) rows - dividerIndex else entry?.unreadCount ?: 0
    return UnreadBanner(key, dividerIndex.takeIf { it >= 0 }, count, loadingOlder)
}

/** The strip: a raised card with the accent's border, its label, a primary button and Mark as read. */
@Composable internal fun UnreadBannerStrip(banner: UnreadBanner, onJump: () -> Unit, onRead: () -> Unit, modifier: Modifier = Modifier) {
    val shape = ControlShape
    Row(
        modifier.widthIn(max = 520.dp).entrance(MOTION_FAST, dy = (-6).dp)
            .dropShadow(shape, Shadow(16.dp, color = Color.Black.copy(alpha = 0.28f), offset = DpOffset(0.dp, 4.dp)))
            .background(SurfaceRaised, shape)
            .border(1.dp, TerracottaBorder, shape)
            .semantics { paneTitle = "Unread messages"; contentDescription = "Unread messages" }
            .padding(start = 14.dp, top = 6.dp, end = 8.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(banner.text, Modifier.weight(1f).padding(end = 6.dp), color = chat.caper.android.ui.Text, fontSize = 13.sp,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        Button(
            onJump, Modifier.heightIn(min = 36.dp), enabled = banner.enabled, shape = ItemShape,
            colors = primaryButtonColors(), contentPadding = PaddingValues(horizontal = 10.dp),
        ) { Text(banner.button, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false) }
        OutlinedButton(
            onRead, Modifier.heightIn(min = 36.dp), shape = ItemShape, border = BorderStroke(1.dp, Border),
            colors = ButtonDefaults.outlinedButtonColors(contentColor = TextMuted),
            contentPadding = PaddingValues(horizontal = 10.dp),
        ) { Text("Mark as read", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false) }
    }
}

/**
 * Over the list's top, taking no space. Reads [listState]'s first visible row here, so scrolling recomposes only the
 * banner. [dividerItem] is the divider's row in the list and [dividerMessage] its index of [rows] messages.
 */
@Composable internal fun androidx.compose.foundation.layout.BoxScope.UnreadBannerOverlay(
    listState: androidx.compose.foundation.lazy.LazyListState,
    dismissal: androidx.compose.runtime.MutableState<String?>,
    dividerId: String?, dividerMessage: Int, dividerItem: Int?, rows: Int, entry: UnreadChannel?,
    hasMore: Boolean, loadingOlder: Boolean,
    onLoad: () -> Unit, onJump: (Int) -> Unit, onRead: () -> Unit,
) {
    val above by androidx.compose.runtime.remember(listState, dividerItem) {
        androidx.compose.runtime.derivedStateOf { dividerItem != null && listState.firstVisibleItemIndex > dividerItem }
    }
    val index = if (dividerItem == null) -1 else dividerMessage
    val banner = unreadBanner(dividerId, index, rows, above, entry, hasMore, loadingOlder, dismissal.value) ?: return
    UnreadBannerStrip(
        banner,
        onJump = {
            val item = dividerItem
            if (banner.target != null && item != null) {
                dismissal.value = banner.key
                onJump(item)
            } else if (banner.enabled) onLoad()
        },
        onRead = {
            dismissal.value = banner.key
            onRead()
        },
        modifier = Modifier.align(Alignment.TopCenter).padding(start = 12.dp, top = 10.dp, end = 12.dp),
    )
}
