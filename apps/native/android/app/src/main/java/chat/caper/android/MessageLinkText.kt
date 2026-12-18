package chat.caper.android

import android.content.ClipData
import android.content.ClipboardManager
import android.util.LruCache
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.ParagraphStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.ResolvedTextDirection
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.data.FormattedRun
import chat.caper.android.data.highlightCode
import chat.caper.android.data.languageDisplayName
import chat.caper.android.ui.Border
import chat.caper.android.ui.CaperThemeStore
import chat.caper.android.ui.LinkBlue
import kotlinx.coroutines.delay
import chat.caper.android.ui.ItemShape
import chat.caper.android.ui.RadiusSmall

private class MessagePillCache {
    var lastResult: TextLayoutResult? = null
    var lastUrlRanges: List<IntRange> = emptyList()
    var lastSpoilers: List<AnnotatedString.Range<String>> = emptyList()
    var urlRects: List<Rect> = emptyList()
    var spoilerRects: List<Triple<IntRange, Boolean, List<Rect>>> = emptyList()

    fun update(
        result: TextLayoutResult,
        urlRanges: List<IntRange>,
        spoilers: List<AnnotatedString.Range<String>>,
    ) {
        if (lastResult === result && lastUrlRanges === urlRanges && lastSpoilers === spoilers) return
        lastResult = result
        lastUrlRanges = urlRanges
        lastSpoilers = spoilers
        urlRects = computePillRects(result, urlRanges)
        spoilerRects = if (spoilers.isEmpty()) emptyList() else spoilers.map { spoiler ->
            val range = spoiler.start until spoiler.end
            Triple(range, spoiler.item == SPOILER_SHOWN, computePillRects(result, listOf(range)))
        }
    }
}

/**
 * Visual-only padding preserves source text, wrapping, selection and Compose's link semantics.
 * Also draws [QuoteBlock] bars and [SpoilerText] backgrounds; while a spoiler is hidden, TalkBack hears
 * "Spoiler, reveal" in its place and gets a custom action that reveals it, beside [actions].
 */
@Composable internal fun MessageLinkText(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    fontSize: TextUnit = TextUnit.Unspecified,
    lineHeight: TextUnit = TextUnit.Unspecified,
    maxLines: Int = Int.MAX_VALUE,
    actions: List<CustomAccessibilityAction> = emptyList(),
) {
    // Read only inside drawBehind so onTextLayout invalidates draw without triggering recomposition.
    var layout by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    val pillCache = remember { MessagePillCache() }
    val spoilers = remember(text) { text.getStringAnnotations(SpoilerText, 0, text.length) }
    val reveals = remember(text) {
        text.getLinkAnnotations(0, text.length).mapNotNull { link ->
            val item = link.item as? LinkAnnotation.Clickable ?: return@mapNotNull null
            if (item.tag != SpoilerReveal) return@mapNotNull null
            CustomAccessibilityAction(SPOILER_REVEAL_LABEL) { item.linkInteractionListener?.onClick(item); true }
        }
    }
    val hasSpoilers = spoilers.isNotEmpty()
    // Web fades a revealed spoiler's background from the hidden one, over the fast motion token.
    val still = if (hasSpoilers) reducedMotion() else true
    val shown = remember(spoilers) {
        if (spoilers.isEmpty()) emptySet()
        else spoilers.filter { it.item == SPOILER_SHOWN }.map { it.start until it.end }.toSet()
    }
    var previous by remember { mutableStateOf(shown) }
    val revealing = remember(hasSpoilers) { if (hasSpoilers) Animatable(1f) else null }
    val arriving = remember(shown) { if (shown.isEmpty()) emptySet() else shown - previous }
    if (hasSpoilers) {
        LaunchedEffect(shown) {
            previous = shown
            if (arriving.isNotEmpty() && !still) {
                revealing?.snapTo(0f)
                revealing?.animateTo(1f, tween(MOTION_FAST, easing = EaseOut))
            }
        }
    } else if (previous.isNotEmpty()) {
        previous = emptySet()
    }
    val described = if (reveals.isEmpty() && actions.isEmpty()) Modifier else Modifier.semantics {
        customActions = actions + reveals
        if (reveals.isNotEmpty()) contentDescription = spokenText(text)
    }
    val urlRanges = remember(text) {
        text.getLinkAnnotations(0, text.length)
            .filter { it.item is LinkAnnotation.Url }
            .map { it.start until it.end }
    }
    Text(
        text,
        modifier.then(described).drawBehind {
            val result = layout ?: return@drawBehind
            pillCache.update(result, urlRanges, spoilers)
            // Until the fade starts, a just-revealed spoiler keeps its hidden colour rather than flashing.
            for ((range, isShown, rects) in pillCache.spoilerRects) {
                val spoilerTint = if (range !in arriving) {
                    if (isShown) SpoilerShown else Border
                } else if (previous != shown) Border else lerp(Border, SpoilerShown, revealing?.value ?: 1f)
                drawCachedPills(rects, spoilerTint, 0f, 0f)
            }
            drawQuoteBars(result)
            // Clickable mentions/history deliberately do not receive the URL treatment.
            drawCachedPills(pillCache.urlRects, LinkBlue.copy(alpha = 0.10f), 2.dp.toPx(), 1.dp.toPx())
        },
        color = color, fontSize = fontSize, lineHeight = lineHeight,
        overflow = if (maxLines == Int.MAX_VALUE) TextOverflow.Clip else TextOverflow.Ellipsis, maxLines = maxLines,
        inlineContent = messageInlineContent(), onTextLayout = { layout = it },
    )
}

/** String annotation over a quote block's text, drawn with a bar beside it. */
internal const val QuoteBlock = "quote"
/** String annotation over one spoiler: [SPOILER_HIDDEN], [SPOILER_SHOWN] or, in a draft, [SPOILER_DRAFT]. */
internal const val SpoilerText = "spoiler"
internal const val SPOILER_HIDDEN = "hidden"
internal const val SPOILER_SHOWN = "shown"
internal const val SPOILER_DRAFT = "draft"
/** Tag of the link that reveals a hidden spoiler. */
internal const val SpoilerReveal = "spoiler"
internal const val SPOILER_REVEAL_LABEL = "Spoiler, reveal"
private val SpoilerShown = Color.White.copy(alpha = 0.06f)
private val InlineCodeBg = Color(0x22808080)
private val QuoteParagraph = ParagraphStyle(textIndent = TextIndent(15.sp, 15.sp))

/** A run's inline styles, or null without any; [drawFormatting] draws its spoiler and quote. */
internal fun FormattedRun.spanStyle(): SpanStyle? {
    if (!bold && !italic && !underline && !strikethrough && !code && !codeBlock) return null
    return SpanStyle(
        fontWeight = if (bold) FontWeight.Bold else null,
        fontStyle = if (italic) FontStyle.Italic else null,
        fontFamily = if (code || codeBlock) FontFamily.Monospace else null,
        background = if (code || codeBlock) InlineCodeBg else Color.Unspecified,
        textDecoration = listOfNotNull(TextDecoration.Underline.takeIf { underline }, TextDecoration.LineThrough.takeIf { strikethrough })
            .takeIf { it.isNotEmpty() }?.let { TextDecoration.combine(it) },
    )
}

private fun syntaxTokenColor(kind: Int, isLight: Boolean): Color? = if (isLight) when (kind) {
    1 -> Color(0xFF7C3AED) // Keyword
    2 -> Color(0xFF3D6B22) // String
    3 -> Color(0xFF71717A) // Comment
    4 -> Color(0xFFB45309) // Number
    5 -> Color(0xFF0369A1) // Type
    6 -> Color(0xFF1D4ED8) // Function
    7 -> Color(0xFF9A3412) // Attribute
    8 -> Color(0xFF15803D) // Addition
    9 -> Color(0xFFBE123C) // Deletion
    else -> null
} else when (kind) {
    1 -> Color(0xFFC695FF) // Keyword
    2 -> Color(0xFF87BC5C) // String
    3 -> Color(0xFF8C929C) // Comment
    4 -> Color(0xFFE5A869) // Number
    5 -> Color(0xFF7CC7FF) // Type
    6 -> Color(0xFF99C7F5) // Function
    7 -> Color(0xFFE5C07B) // Attribute
    8 -> Color(0xFF4ADE80) // Addition
    9 -> Color(0xFFFF7182) // Deletion
    else -> null
}

private val codeHighlightCache = LruCache<Pair<Int, String>, List<chat.caper.android.data.CodeToken>>(128)

private fun cachedHighlightCode(code: String, languageId: Int): List<chat.caper.android.data.CodeToken> {
    val key = languageId to code
    return codeHighlightCache[key] ?: highlightCode(code, languageId).also { codeHighlightCache.put(key, it) }
}

@Composable internal fun CodeBlockCard(code: String, languageId: Int, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val isLight = CaperThemeStore.active.isLight
    val palette = CaperThemeStore.active
    var copied by remember(code) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1800)
            copied = false
        }
    }
    val highlighted = remember(code, languageId, isLight) {
        val tokens = cachedHighlightCode(code, languageId)
        buildAnnotatedString {
            append(code)
            for (tok in tokens) {
                val color = syntaxTokenColor(tok.kind, isLight) ?: continue
                addStyle(SpanStyle(color = color), tok.start, tok.end)
            }
        }
    }
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = palette.surface,
        shape = ItemShape,
        border = BorderStroke(1.dp, palette.border),
    ) {
        Column(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().background(palette.surfaceRaised).padding(horizontal = 10.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    languageDisplayName(languageId).uppercase(),
                    color = palette.textMuted,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = 0.6.sp,
                )
                TextButton(
                    onClick = {
                        context.getSystemService(ClipboardManager::class.java)
                            ?.setPrimaryClip(ClipData.newPlainText("Code", code))
                        copied = true
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                    modifier = Modifier.height(26.dp),
                ) {
                    Text(if (copied) "Copied" else "Copy", color = palette.textMuted, fontSize = 11.sp)
                }
            }
            Box(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(10.dp)) {
                Text(
                    highlighted,
                    color = palette.text,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.5.sp,
                    lineHeight = 18.sp,
                    softWrap = false,
                )
            }
        }
    }
}

/** What TalkBack reads while spoilers are hidden: each in its place as "Spoiler, reveal", without icon placeholders. */
private fun spokenText(text: AnnotatedString): String {
    val hidden = text.getStringAnnotations(SpoilerText, 0, text.length).filter { it.item == SPOILER_HIDDEN }
    return buildString {
        var cursor = 0
        for (spoiler in hidden) {
            append(text.text, cursor, spoiler.start)
            append(SPOILER_REVEAL_LABEL)
            cursor = spoiler.end
        }
        append(text.text, cursor, text.length)
    }.replace("\uFFFD", "").replace(QUOTE_BREAK, '\n')
}

private const val QUOTE_BREAK = '\u200B'

/**
 * [text] (displayed text) for quote [blocks]: each block becomes its own paragraph, and Compose already
 * breaks lines between paragraphs, so the plain newline at a block's edge is drawn as a zero-width
 * space. Lengths, and so every offset, stay the same.
 */
internal fun quoteBreaks(text: String, blocks: List<IntRange>): String {
    if (blocks.isEmpty()) return text
    val chars = text.toCharArray()
    for (block in blocks) {
        if (block.first > 0 && chars[block.first - 1] == '\n') chars[block.first - 1] = QUOTE_BREAK
        if (block.last + 1 < chars.size && chars[block.last + 1] == '\n') chars[block.last + 1] = QUOTE_BREAK
    }
    return String(chars)
}

/**
 * Indents quote block [start]..[end] of [text] (built from [quoteBreaks]) and marks it for its bar. The break
 * after it joins its paragraph, so a caret before that break still sits at the quote's end.
 */
internal fun AnnotatedString.Builder.addQuoteBlock(text: CharSequence, start: Int, end: Int) {
    addStyle(QuoteParagraph, start, if (end < text.length && text[end] == QUOTE_BREAK) end + 1 else end)
    addStringAnnotation(QuoteBlock, "", start, end)
}

/**
 * A 3dp bar beside each quote block and rounded backgrounds behind spoilers, as web's
 * `.chat-quote` and `.chat-spoiler`. [spoilerColor] can override a spoiler's colour.
 */
internal fun DrawScope.drawFormatting(result: TextLayoutResult, spoilerColor: (IntRange) -> Color? = { null }) {
    val text = result.layoutInput.text
    text.getStringAnnotations(SpoilerText, 0, text.length).forEach { spoiler ->
        val range = spoiler.start until spoiler.end
        val color = spoilerColor(range) ?: if (spoiler.item == SPOILER_SHOWN) SpoilerShown else Border
        drawCachedPills(computePillRects(result, listOf(range)), color, 0f, 0f)
    }
    drawQuoteBars(result)
}

private fun DrawScope.drawQuoteBars(result: TextLayoutResult) {
    val text = result.layoutInput.text
    text.getStringAnnotations(QuoteBlock, 0, text.length).forEach { block ->
        if (block.start >= block.end) return@forEach
        val first = result.getLineForOffset(block.start)
        val last = result.getLineForOffset(block.end - 1)
        if (first >= result.lineCount) return@forEach
        val top = result.getLineTop(first)
        val bottom = result.getLineBottom(minOf(last, result.lineCount - 1))
        val width = 3.dp.toPx()
        val x = if (result.getParagraphDirection(block.start) == ResolvedTextDirection.Rtl) size.width - width else 0f
        drawRect(Border, Offset(x, top), Size(width, bottom - top))
    }
}

private class DraftPillCache {
    var lastResult: TextLayoutResult? = null
    var spoilerRects: List<Pair<Boolean, List<androidx.compose.ui.geometry.Rect>>> = emptyList()
    var linkRects: List<androidx.compose.ui.geometry.Rect> = emptyList()
    var linkIcons: List<androidx.compose.ui.geometry.Rect> = emptyList()

    fun update(result: TextLayoutResult) {
        if (lastResult === result) return
        lastResult = result
        val text = result.layoutInput.text
        spoilerRects = text.getStringAnnotations(SpoilerText, 0, text.length).map { spoiler ->
            (spoiler.item == SPOILER_SHOWN) to computePillRects(result, listOf(spoiler.start until spoiler.end))
        }
        val links = text.getStringAnnotations(DraftLinkPill, 0, text.length)
        linkRects = computePillRects(result, links.map { it.start until it.end })
        linkIcons = links.map { result.getBoundingBox(it.start) }
    }
}

/** Attached to the inner editor, so decorations scroll with text, not the field chrome. */
@Composable internal fun Modifier.draftLinkPills(layout: () -> TextLayoutResult?): Modifier {
    val icon = painterResource(R.drawable.lucide_link)
    val cache = remember { DraftPillCache() }
    return drawBehind {
        val result = layout() ?: return@drawBehind
        cache.update(result)
        for ((isShown, rects) in cache.spoilerRects) {
            drawCachedPills(rects, if (isShown) SpoilerShown else Border, 0f, 0f)
        }
        drawQuoteBars(result)
        drawCachedPills(cache.linkRects, LinkBlue.copy(alpha = 0.10f), 2.dp.toPx(), 1.dp.toPx())
        for (bounds in cache.linkIcons) {
            // Scale with the reserved em (and therefore with the user's text size).
            val side = minOf(bounds.width * 0.78f, bounds.height)
            translate(bounds.left, bounds.center.y - side / 2) {
                with(icon) { draw(Size(side, side), colorFilter = ColorFilter.tint(LinkBlue)) }
            }
        }
    }
}

private fun computePillRects(result: TextLayoutResult, ranges: List<IntRange>): List<androidx.compose.ui.geometry.Rect> {
    if (ranges.isEmpty()) return emptyList()
    return buildList(ranges.size) {
        ranges.forEach { range ->
            if (range.isEmpty()) return@forEach
            val first = result.getLineForOffset(range.first)
            val last = result.getLineForOffset(range.last)
            for (line in first..last) {
                val start = maxOf(range.first, result.getLineStart(line))
                val end = minOf(range.last + 1, result.getLineEnd(line, visibleEnd = true))
                if (start >= end) continue
                val bounds = result.getPathForRange(start, end).getBounds()
                if (!bounds.isEmpty) add(bounds)
            }
        }
    }
}

private fun DrawScope.drawCachedPills(rects: List<androidx.compose.ui.geometry.Rect>, color: Color, padX: Float, padY: Float) {
    if (rects.isEmpty()) return
    val radius = CornerRadius(RadiusSmall.toPx())
    for (bounds in rects) {
        drawRoundRect(
            color,
            Offset(bounds.left - padX, bounds.top - padY),
            Size(bounds.width + padX * 2, bounds.height + padY * 2),
            radius,
        )
    }
}
