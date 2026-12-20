package chat.caper.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.util.LruCache
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.EmptyPath
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathNode
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp
import androidx.core.graphics.PathParser
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * The 800 bundled mascots: 100 designs in eight hues (`shared/avatars/characters.json`, exported by
 * scripts/generate-avatar-vectors.mjs), drawn from the same paths and colors as web's SVGs. An
 * avatar ID is `hue * 100 + design`; never reorder them.
 */
internal object AvatarArtwork {
    const val COUNT = 800
    private const val CIRCLE = "M128 0A128 128 0 1 1 128 256A128 128 0 1 1 128 0Z"

    /** One path in a design's own 256 × 256 space; [fills] is its color in each hue. */
    @Serializable private class Layer(val d: String, val x: Float, val y: Float, val fills: List<String>)

    /** The file's lines: line 1 + design is that design's layers, parsed on first use. */
    private var lines: List<String>? = null
    private val designs = arrayOfNulls<List<Layer>>(100)
    private val parsedPaths = arrayOfNulls<List<List<PathNode>>>(100)
    private val circlePathNodes: List<PathNode> by lazy { addPathNodes(CIRCLE) }
    private val json = Json { ignoreUnknownKeys = true }

    /**
     * Built vectors. Compose holds the vectors it builds only weakly, so after each garbage
     * collection (frequent while a list flings) every avatar would rebuild on the main thread.
     */
    private val vectors = LruCache<Int, ImageVector>(192)

    private fun design(context: Context, index: Int): List<Layer>? {
        if (index !in 0 until COUNT) return null
        synchronized(this) {
            designs[index % 100]?.let { return it }
            val all = lines ?: context.applicationContext.assets.open("characters.json").bufferedReader().use { it.readLines() }
                .also { lines = it }
            return json.decodeFromString<List<Layer>>(all[1 + index % 100].removeSuffix(",")).also { designs[index % 100] = it }
        }
    }

    /** Reads `characters.json` off the main thread so the first avatar never stalls UI composition. */
    fun preload(context: Context) {
        synchronized(this) {
            if (lines == null) {
                lines = context.applicationContext.assets.open("characters.json").bufferedReader().use { it.readLines() }
            }
        }
    }

    /** Fast non-blocking cache lookup for UI composition. */
    fun cachedVector(index: Int, branding: Boolean = false): ImageVector? {
        if (index !in 0 until COUNT) return null
        return vectors[if (branding) COUNT + index else index]
    }

    /** Releases cached mascot vectors, parsed layers/paths, and raw JSON lines under memory pressure. */
    fun trimMemory() {
        vectors.evictAll()
        synchronized(this) {
            lines = null
            designs.fill(null)
            parsedPaths.fill(null)
        }
    }

    private fun pathNodes(designIndex: Int, layers: List<Layer>): List<List<PathNode>> {
        synchronized(this) {
            parsedPaths[designIndex]?.let { return it }
            return layers.map { addPathNodes(it.d) }.also { parsedPaths[designIndex] = it }
        }
    }

    private fun color(layer: Layer, index: Int) = android.graphics.Color.parseColor(layer.fills[index / 100])

    /**
     * Avatar [index] as a vector: its tile and character in a circle, or with [branding] the
     * character alone, for in-app wordmarks. The same groups the generated VectorDrawables had.
     */
    fun vector(context: Context, index: Int, branding: Boolean = false): ImageVector? {
        val key = if (branding) COUNT + index else index
        vectors[key]?.let { return it }
        val layers = design(context, index) ?: return null
        val paths = pathNodes(index % 100, layers)
        val builder = ImageVector.Builder(
            defaultWidth = 256.dp, defaultHeight = 256.dp, viewportWidth = 256f, viewportHeight = 256f,
        )
        builder.addGroup(clipPathData = if (branding) EmptyPath else circlePathNodes)
        val start = if (branding) 1 else 0
        for (i in start until layers.size) {
            val layer = layers[i]
            builder.addGroup(translationX = layer.x, translationY = layer.y)
            builder.addPath(paths[i], fill = SolidColor(Color(color(layer, index))))
            builder.clearGroup()
        }
        builder.clearGroup()
        return builder.build().also { vectors.put(key, it) }
    }

    /** Avatar [index] drawn into a [size]-pixel square, as notifications and shortcuts show it. */
    fun bitmap(context: Context, index: Int, size: Int): Bitmap? {
        val layers = design(context, index) ?: return null
        val bitmap = createBitmap(size, size)
        val canvas = Canvas(bitmap)
        canvas.scale(size / 256f, size / 256f)
        canvas.clipPath(PathParser.createPathFromPathData(CIRCLE))
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        for (layer in layers) {
            paint.color = color(layer, index)
            canvas.withTranslation(layer.x, layer.y) { drawPath(PathParser.createPathFromPathData(layer.d), paint) }
        }
        return bitmap
    }
}
