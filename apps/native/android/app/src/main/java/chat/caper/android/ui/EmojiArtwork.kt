package chat.caper.android.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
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
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

private val SEARCH_CATEGORY_NAMES = mapOf(
    "smileys_people" to "smileys people",
    "animals_nature" to "animals nature",
    "food_drink" to "food drink",
    "travel_places" to "travel places",
    "activities" to "activities",
    "objects" to "objects",
    "symbols" to "symbols",
    "flags" to "flags",
)

private fun lowercaseIfNeeded(value: String): String {
    for (i in 0 until value.length) {
        if (value[i].isUpperCase()) return value.lowercase(java.util.Locale.ROOT)
    }
    return value
}

@Serializable data class EmojiEntry(
    val id: String, val emoji: String, val name: String, val keywords: String, val category: String,
    val selectable: Boolean, val sheet: Int, val x: Int, val y: Int,
) {
    @kotlinx.serialization.Transient val searchName: String = lowercaseIfNeeded(name)
    @kotlinx.serialization.Transient val searchKeywords: String = lowercaseIfNeeded(keywords)
    @kotlinx.serialization.Transient val searchCategory: String =
        SEARCH_CATEGORY_NAMES[category] ?: lowercaseIfNeeded(category.replace('_', ' '))
}

private val PICKER_CATEGORY_RANK = mapOf(
    "smileys_people" to 0, "animals_nature" to 1, "food_drink" to 2, "travel_places" to 3,
    "activities" to 4, "objects" to 5, "symbols" to 6, "flags" to 7,
)

internal val emojiPickerEntryOrder: Comparator<EmojiEntry> = compareBy<EmojiEntry>(
    { entry -> PICKER_CATEGORY_RANK[entry.category] ?: PICKER_CATEGORY_RANK.size },
    {
        val point = it.id.substringBefore('-').toIntOrNull(16) ?: 0
        when {
            it.category != "smileys_people" || point in 0x1f600..0x1f64f -> 0
            "face" in it.name || "face" in it.keywords.split(' ') -> 1
            else -> 2
        }
    },
)

internal object EmojiArtwork {
    private const val CELL_EDGE = 128
    private val crops = LruCache<String, Bitmap>(192)
    /**
     * Decoded sheets (2048² ARGB, about 16 MB each), sized in bytes: up to four sheets, and never
     * more than an eighth of the heap, so the picker stops re-decoding sheets as it scrolls. They
     * stay only for a run of crops: once none has needed one for [SHEET_IDLE_MS] they are released,
     * as the cache alone would keep them for the whole session.
     */
    private val pages = object : LruCache<Int, Bitmap>(
        minOf(Runtime.getRuntime().maxMemory() / 8, 64L * 1024 * 1024).coerceIn(1L, Int.MAX_VALUE.toLong()).toInt(),
    ) {
        override fun sizeOf(key: Int, value: Bitmap) = value.byteCount
    }
    private val sheetLocks = ConcurrentHashMap<Int, Any>()
    private const val SHEET_IDLE_MS = 5_000L
    /** When a crop last needed a sheet ([SystemClock.uptimeMillis]), and whether their release is scheduled. */
    @Volatile private var sheetUsedAt = 0L
    private val sheetReleaseScheduled = AtomicBoolean(false)
    private val sheetRelease by lazy { Handler(Looper.getMainLooper()) }
    @Volatile private var catalog: List<EmojiEntry>? = null
    @Volatile private var pickerEntries: List<EmojiEntry>? = null
    @Volatile private var names: Map<String, String>? = null
    /** The catalog by ID, built once; the first entry wins, as a scan would find it. */
    @Volatile private var entries: Map<String, EmojiEntry>? = null

    /**
     * The catalog, read once (MainActivity starts it off the main thread at launch). The shared
     * autocomplete searches the same bytes, and the name, ID, and sorted picker lookups are built with it.
     */
    fun catalog(context: Context): List<EmojiEntry> {
        catalog?.let { return it }
        return synchronized(this) {
            catalog ?: load(context.applicationContext.assets.open("catalog.json").use { it.readBytes() })
        }
    }

    /** Pre-filtered and pre-sorted selectable emoji for the picker, computed once inside [load]. */
    fun pickerCatalog(context: Context): List<EmojiEntry> = pickerEntries ?: synchronized(this) {
        catalog(context)
        pickerEntries!!
    }

    private fun load(bytes: ByteArray): List<EmojiEntry> = synchronized(this) {
        chat.caper.android.data.CaperMobile.emojiCatalog(bytes)
        Json { ignoreUnknownKeys = true }.decodeFromString<List<EmojiEntry>>(bytes.decodeToString()).also { list ->
            names = emojiNameIndex(list)
            entries = HashMap<String, EmojiEntry>(list.size * 2).apply { list.forEach { entry -> putIfAbsent(entry.id, entry) } }
            pickerEntries = list.filter { it.selectable }.sortedWith(emojiPickerEntryOrder)
            catalog = list
        }
    }

    /** The catalog's dash-separated name ("thumbs-up"), or null when it has none. */
    fun name(context: Context, emoji: String): String? {
        val index = names ?: synchronized(this) { catalog(context); names!! }
        return emojiName(emoji, index)
    }

    /** Non-blocking catalog lookup for UI composition; returns null until background preload finishes. */
    fun catalogIfLoaded(): List<EmojiEntry>? = catalog

    /** Non-blocking picker catalog lookup for UI composition; returns null until background preload finishes. */
    fun pickerCatalogIfLoaded(): List<EmojiEntry>? = pickerEntries

    /** Non-blocking name lookup for UI composition; returns null until the background catalog finishes loading. */
    fun nameIfLoaded(emoji: String): String? = names?.let { emojiName(emoji, it) }

    fun id(emoji: String): String {
        val len = emoji.length
        var hasZwj = false
        var i = 0
        while (i < len) {
            val cp = Character.codePointAt(emoji, i)
            if (cp == 0x200d) {
                hasZwj = true
                break
            }
            i += Character.charCount(cp)
        }
        val sb = StringBuilder(len * 4)
        i = 0
        while (i < len) {
            val cp = Character.codePointAt(emoji, i)
            i += Character.charCount(cp)
            if (!hasZwj && cp == 0xfe0f) continue
            if (sb.isNotEmpty()) sb.append('-')
            sb.append(Integer.toHexString(cp))
        }
        return sb.toString()
    }

    /** Fast non-blocking lookup of an already-cropped emoji bitmap in memory. */
    fun cached(emoji: String): Bitmap? = crops.get(id(emoji))

    /** Releases full decoded 2048² sheets under memory pressure while keeping a small crop cache. */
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
            pages.get(entry.sheet) ?: context.applicationContext.assets.open("sheet-${entry.sheet}.webp").use {
                BitmapFactory.decodeStream(it)
            }?.also { pages.put(entry.sheet, it) }
        } ?: return null
        // After the sheet is cached, so a release always follows its last use.
        sheetUsedAt = SystemClock.uptimeMillis()
        scheduleSheetRelease(SHEET_IDLE_MS)
        return Bitmap.createBitmap(sheet, entry.x, entry.y, CELL_EDGE, CELL_EDGE).also {
            crops.put(id, it)
        }
    }

    /** Releases the decoded sheets once no crop has needed one for [SHEET_IDLE_MS]; the crops stay. */
    private fun scheduleSheetRelease(delayMs: Long) {
        if (!sheetReleaseScheduled.compareAndSet(false, true)) return
        sheetRelease.postDelayed({
            sheetReleaseScheduled.set(false)
            val idle = SystemClock.uptimeMillis() - sheetUsedAt
            if (idle >= SHEET_IDLE_MS) pages.evictAll() else scheduleSheetRelease(SHEET_IDLE_MS - idle)
        }, delayMs)
    }
}

/**
 * Reactions are stored fully qualified ("❤️" is U+2764 U+FE0F) while the catalog
 * keys some emoji without U+FE0F, so names are matched with it removed on both
 * sides. Picker entries win over unqualified duplicates, and entries whose name
 * is only their code-point ID have no name.
 */
internal fun emojiNameIndex(catalog: List<EmojiEntry>): Map<String, String> {
    val index = HashMap<String, String>(catalog.size * 2)
    for (entry in catalog) {
        if (entry.selectable && entry.name.isNotBlank() && entry.name != entry.id) {
            index.putIfAbsent(withoutVariationSelectors(entry.emoji), entry.name)
        }
    }
    for (entry in catalog) {
        if (!entry.selectable && entry.name.isNotBlank() && entry.name != entry.id) {
            index.putIfAbsent(withoutVariationSelectors(entry.emoji), entry.name)
        }
    }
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
