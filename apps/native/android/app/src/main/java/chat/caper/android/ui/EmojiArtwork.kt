package chat.caper.android.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

@Serializable data class EmojiEntry(
    val id: String, val emoji: String, val name: String, val keywords: String, val category: String,
    val selectable: Boolean, val sheet: Int, val x: Int, val y: Int,
)

internal object EmojiArtwork {
    private const val CELL_EDGE = 128
    private val crops = LruCache<String, Bitmap>(192)
    /**
     * Decoded sheets (2048² ARGB, about 16 MB each), sized in bytes: up to four sheets, and never
     * more than an eighth of the heap, so the picker stops re-decoding sheets as it scrolls.
     */
    private val pages = object : LruCache<Int, Bitmap>(
        minOf(Runtime.getRuntime().maxMemory() / 8, 64L * 1024 * 1024).coerceIn(1L, Int.MAX_VALUE.toLong()).toInt(),
    ) {
        override fun sizeOf(key: Int, value: Bitmap) = value.byteCount
    }
    private val sheetLocks = ConcurrentHashMap<Int, Any>()
    @Volatile private var catalog: List<EmojiEntry>? = null
    @Volatile private var names: Map<String, String>? = null
    /** The catalog by ID, built once; the first entry wins, as a scan would find it. */
    @Volatile private var entries: Map<String, EmojiEntry>? = null

    /**
     * The catalog, read once (MainActivity starts it off the main thread at launch). The shared
     * autocomplete searches the same bytes, and the name and ID lookups are built with it.
     */
    fun catalog(context: Context): List<EmojiEntry> {
        catalog?.let { return it }
        return synchronized(this) {
            catalog ?: load(context.assets.open("catalog.json").use { it.readBytes() })
        }
    }

    private fun load(bytes: ByteArray): List<EmojiEntry> = synchronized(this) {
        chat.caper.android.data.CaperMobile.emojiCatalog(bytes)
        Json { ignoreUnknownKeys = true }.decodeFromString<List<EmojiEntry>>(bytes.decodeToString()).also {
            names = emojiNameIndex(it)
            entries = HashMap<String, EmojiEntry>().apply { it.forEach { entry -> putIfAbsent(entry.id, entry) } }
            catalog = it
        }
    }

    /** The catalog's dash-separated name ("thumbs-up"), or null when it has none. */
    fun name(context: Context, emoji: String): String? {
        val index = names ?: synchronized(this) { catalog(context); names!! }
        return emojiName(emoji, index)
    }

    /** Non-blocking name lookup for UI composition; returns null until the background catalog finishes loading. */
    fun nameIfLoaded(emoji: String): String? = names?.let { emojiName(emoji, it) }

    fun id(emoji: String): String {
        val points = emoji.codePoints().toArray()
        val zwj = points.contains(0x200d)
        return points.filter { zwj || it != 0xfe0f }.joinToString("-") { it.toString(16) }
    }

    /** Fast non-blocking lookup of an already-cropped emoji bitmap in memory. */
    fun cached(emoji: String): Bitmap? = crops.get(id(emoji))

    /** Releases full decoded 2048² PNG sheets under memory pressure while keeping a small crop cache. */
    fun trimMemory() {
        pages.evictAll()
        crops.trimToSize(64)
    }

    fun bitmap(context: Context, emoji: String): Bitmap? {
        val id = id(emoji)
        crops.get(id)?.let { return it }
        val index = entries ?: synchronized(this) { catalog(context); entries!! }
        val entry = index[id] ?: return null
        val sheetLock = sheetLocks.computeIfAbsent(entry.sheet) { Any() }
        val sheet = pages.get(entry.sheet) ?: synchronized(sheetLock) {
            pages.get(entry.sheet) ?: context.assets.open("sheet-${entry.sheet}.png").use {
                BitmapFactory.decodeStream(it)
            }?.also { pages.put(entry.sheet, it) }
        } ?: return null
        return Bitmap.createBitmap(sheet, entry.x, entry.y, CELL_EDGE, CELL_EDGE).also {
            crops.put(id, it)
        }
    }
}

/**
 * Reactions are stored fully qualified ("❤️" is U+2764 U+FE0F) while the catalog
 * keys some emoji without U+FE0F, so names are matched with it removed on both
 * sides. Picker entries win over unqualified duplicates, and entries whose name
 * is only their code-point ID have no name.
 */
internal fun emojiNameIndex(catalog: List<EmojiEntry>): Map<String, String> {
    val index = HashMap<String, String>()
    catalog.filter { it.name.isNotBlank() && it.name != it.id }
        .sortedByDescending { it.selectable }
        .forEach { index.putIfAbsent(withoutVariationSelectors(it.emoji), it.name) }
    return index
}

internal fun emojiName(emoji: String, index: Map<String, String>): String? = index[withoutVariationSelectors(emoji)]

private fun withoutVariationSelectors(emoji: String) = emoji.replace("\uFE0F", "")

@Composable internal fun EmojiImage(emoji: String, description: String?, modifier: Modifier = Modifier) {
    val cached = remember(emoji) { EmojiArtwork.cached(emoji)?.asImageBitmap() }
    if (cached != null) {
        Image(cached, description, modifier, filterQuality = FilterQuality.High)
        return
    }
    val context = LocalContext.current
    val loaded by produceState<Pair<String, ImageBitmap?>>(initialValue = emoji to null, key1 = emoji) {
        value = emoji to withContext(Dispatchers.IO) {
            EmojiArtwork.bitmap(context.applicationContext, emoji)?.asImageBitmap()
        }
    }
    val bitmap = loaded.second.takeIf { loaded.first == emoji }
    if (bitmap != null) Image(bitmap, description, modifier, filterQuality = FilterQuality.High)
    else Spacer(modifier)
}
