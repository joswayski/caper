package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.data.messageLink
import chat.caper.android.data.messageLinkRanges
import chat.caper.android.model.ForwardSource
import chat.caper.android.ui.Border
import chat.caper.android.ui.TextMuted
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import android.os.SystemClock
import chat.caper.android.ui.CardShape
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred

/** How rows resolve and open message links; CaperApp provides the signed-in account's. */
internal class MessageLinks(
    val resolve: suspend (channel: String, message: String) -> ForwardSource?,
    val open: (url: String) -> Unit,
) {
    private data class CachedEntry(val value: ForwardSource?, val fetchedAtMs: Long)

    private val lock = Any()
    private val cache = object : LinkedHashMap<Pair<String, String>, CachedEntry>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Pair<String, String>, CachedEntry>?): Boolean =
            size > MAX_CACHE_ENTRIES
    }
    private val inflight = HashMap<Pair<String, String>, Deferred<ForwardSource?>>()

    fun cached(channel: String, message: String, nowMs: Long = SystemClock.elapsedRealtime()): ForwardSource? {
        val entry = synchronized(lock) { cache[channel to message] } ?: return null
        return if (nowMs - entry.fetchedAtMs < REFRESH_MS) entry.value else null
    }

    fun clearCache() {
        synchronized(lock) { cache.clear() }
    }

    fun hasFreshCache(channel: String, message: String, nowMs: Long = SystemClock.elapsedRealtime()): Boolean {
        val entry = synchronized(lock) { cache[channel to message] } ?: return false
        return nowMs - entry.fetchedAtMs < REFRESH_MS
    }

    suspend fun resolveCached(channel: String, message: String, forceRefresh: Boolean = false): ForwardSource? {
        val key = channel to message
        val now = SystemClock.elapsedRealtime()
        var existingDeferred: Deferred<ForwardSource?>? = null
        var ownedDeferred: CompletableDeferred<ForwardSource?>? = null
        synchronized(lock) {
            if (!forceRefresh) {
                val entry = cache[key]
                if (entry != null && now - entry.fetchedAtMs < REFRESH_MS) return entry.value
            }
            existingDeferred = inflight[key]
            if (existingDeferred == null) {
                ownedDeferred = CompletableDeferred<ForwardSource?>().also { inflight[key] = it }
            }
        }
        existingDeferred?.let { return it.await() }
        val deferred = ownedDeferred!!
        return try {
            val result = resolve(channel, message)
            synchronized(lock) {
                cache[key] = CachedEntry(result, SystemClock.elapsedRealtime())
                if (inflight[key] === deferred) inflight.remove(key)
            }
            deferred.complete(result)
            result
        } catch (error: Throwable) {
            synchronized(lock) {
                if (inflight[key] === deferred) inflight.remove(key)
            }
            deferred.completeExceptionally(error)
            throw error
        }
    }

    companion object {
        private const val MAX_CACHE_ENTRIES = 128
    }
}
internal val LocalMessageLinks = staticCompositionLocalOf<MessageLinks?> { null }

/** Cards refresh this often while shown, so edits, reactions and deletions follow the original. */
private const val REFRESH_MS = 30_000L

/** Message links in [text], up to five distinct, like link previews. */
internal fun messageLinksIn(text: String): List<Pair<String, String>> =
    messageLinkRanges(text).mapNotNull { messageLink(it.href) }.distinctBy { it.second }.take(5)

/**
 * A live card of each message linked in [text] for readers the API lets see it (author, text,
 * files, embeds, Jump to message), and a neutral "Message you can’t view" for anyone else.
 */
@Composable internal fun MessageLinkCards(text: String, precomputedLinks: List<Pair<String, String>>? = null) {
    val parsed = precomputedLinks ?: remember(text) { messageLinksIn(text) }
    if (parsed.isEmpty()) return
    val links = LocalMessageLinks.current ?: return
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val covered = LocalSpaceGlowPaused.current
    parsed.forEach { (channel, message) ->
        key(channel, message) {
            // Loading and failures keep just the link in the text; nothing claims anything yet.
            var resolved by remember(links, channel, message) {
                mutableStateOf<Result<ForwardSource?>?>(
                    if (links.hasFreshCache(channel, message)) Result.success(links.cached(channel, message)) else null,
                )
            }
            // Refreshes only while the app is in front and Settings doesn't cover it; coming back refreshes a stale card at once.
            LaunchedEffect(links, channel, message, lifecycle, covered) {
                if (covered) return@LaunchedEffect
                lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                    var force = false
                    while (true) {
                        try { resolved = Result.success(links.resolveCached(channel, message, forceRefresh = force)) }
                        catch (error: CancellationException) { throw error }
                        catch (error: Throwable) { if (resolved == null) resolved = Result.failure(error) }
                        force = true
                        delay(REFRESH_MS)
                    }
                }
            }
            val value = resolved?.getOrNull()
            val url = chat.caper.android.data.messageLinkUrl(channel, message)
            when {
                resolved == null || resolved?.isFailure == true -> {}
                value == null -> TextButton({ links.open(url) }, Modifier.padding(start = 62.dp), shape = MaterialTheme.shapes.small) {
                    Text("Message you can’t view", color = TextMuted, fontSize = 12.sp)
                }
                else -> Surface(Modifier.padding(start = 62.dp, end = 18.dp, bottom = 8.dp).fillMaxWidth(), shape = CardShape, border = BorderStroke(1.dp, Border)) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Linked message", color = TextMuted, fontSize = 11.sp)
                        if (value.message.deletedAt != null) Text("This message was deleted.", color = TextMuted)
                        else {
                            SharedOriginal(value.message)
                            MessageEmbeds(value.message.content.embeds)
                        }
                        TextButton({ links.open(url) }, shape = MaterialTheme.shapes.small) { Text("Jump to message") }
                    }
                }
            }
        }
    }
}
