package chat.caper.android.ui

import android.icu.text.BreakIterator
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.*
import androidx.compose.ui.text.TextRange
import androidx.compose.foundation.background
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import chat.caper.android.R
import chat.caper.android.data.FormatStyle
import chat.caper.android.data.selectionStyles
import chat.caper.android.data.toggleFormat
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import chat.caper.android.draftLinkPills
import chat.caper.android.entrance
import chat.caper.android.KeyboardAttachmentInput
import chat.caper.android.MOTION_BASE
import chat.caper.android.MOTION_FAST
import chat.caper.android.reducedMotion
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Locale
import kotlin.math.roundToInt

private val FormatEnterEase = CubicBezierEasing(0.22f, 1f, 0.36f, 1f)
private val FormatExitEase = CubicBezierEasing(0.45f, 0f, 0.2f, 1f)
private val FORMAT_STYLE_BITS = intArrayOf(
    FormatStyle.BOLD, FormatStyle.ITALIC, FormatStyle.UNDERLINE, FormatStyle.STRIKETHROUGH,
    FormatStyle.CODE, FormatStyle.CODE_BLOCK, FormatStyle.QUOTE, FormatStyle.SPOILER,
)

/** Material's usual composer decoration, with non-consuming emoji inspection on its actual text. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun EmojiTextField(
    value: TextFieldValue, onValueChange: (TextFieldValue) -> Unit, modifier: Modifier = Modifier,
    enabled: Boolean = true, maxLines: Int = 6, readOnly: Boolean = false,
    placeholder: (@Composable () -> Unit)? = null,
    visualTransformation: VisualTransformation = chat.caper.android.MentionVisualTransformation(chat.caper.android.MentionSource(emptyList(), false)),
    leadingIcon: (@Composable () -> Unit)? = null, trailingIcon: (@Composable () -> Unit)? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default, keyboardActions: KeyboardActions = KeyboardActions.Default,
    colors: TextFieldColors = OutlinedTextFieldDefaults.colors(),
    /** The frame's corners; floating conversation composers use the 20dp composer radius. */
    shape: androidx.compose.ui.graphics.Shape = MaterialTheme.shapes.small,
    keyboardAttachment: ((android.net.Uri) -> Job?)? = null,
    /** Drawn under the text row inside the same frame (the draft's link preview), growing it. */
    below: (@Composable () -> Unit)? = null,
) = KeyboardAttachmentInput(keyboardAttachment.takeIf { enabled }) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val focusManager = LocalFocusManager.current
    val history = remember { chat.caper.android.data.FormatEditHistory() }
    // The last value this field emitted: any other value came from outside (a draft swap, a send).
    val emitted = remember { arrayOfNulls<TextFieldValue>(1) }
    var restoringHistory by remember { mutableStateOf(false) }
    SideEffect { history.remember(value.text) }
    val clipboard = androidx.compose.ui.platform.LocalClipboard.current
    val latestValue by androidx.compose.runtime.rememberUpdatedState(value)
    val visibleClipboard = remember(clipboard) {
        object : androidx.compose.ui.platform.Clipboard by clipboard {
            override suspend fun setClipEntry(clipEntry: androidx.compose.ui.platform.ClipEntry?) {
                val current = latestValue
                val selected = current.text.substring(current.selection.min, current.selection.max)
                val entry = if (clipEntry?.clipData?.itemCount == 1 && clipEntry.clipData.getItemAt(0).text?.toString() == selected) {
                    androidx.compose.ui.platform.ClipEntry(android.content.ClipData.newPlainText("message",
                        chat.caper.android.data.copiedFormatText(current.text, current.selection.min, current.selection.max)))
                } else clipEntry
                clipboard.setClipEntry(entry)
            }
        }
    }
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val style = LocalTextStyle.current.merge(androidx.compose.ui.text.TextStyle(
        color = if (!enabled) colors.disabledTextColor else if (focused) colors.focusedTextColor else colors.unfocusedTextColor,
    ))
    val textHeight = with(density) { style.lineHeight.toDp() * maxLines }
    val ranges = remember(value.text) {
        val text = value.text
        var needsScan = false
        for (i in 0 until text.length) {
            // Every emoji (including keycaps via U+20E3 / U+FE0F) contains a non-ASCII char.
            if (text[i].code >= 0x80) {
                needsScan = true
                break
            }
        }
        if (!needsScan) emptyList() else {
            val iterator = BreakIterator.getCharacterInstance(Locale.ROOT).apply { setText(text) }
            buildList {
                var start = iterator.first()
                var end = iterator.next()
                while (end != BreakIterator.DONE) {
                    val first = text[start].code
                    val maybeEmoji = first >= 0x80 || (end - start > 1 && (first == '#'.code || first == '*'.code || first in '0'.code..'9'.code))
                    if (maybeEmoji) {
                        EmojiArtwork.nameIfLoaded(text.substring(start, end))?.let { add(Triple(start, end, it)) }
                    }
                    start = end; end = iterator.next()
                }
            }
        }
    }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    var name by remember { mutableStateOf<String?>(null) }
    var anchor by remember { mutableStateOf(Offset.Zero) }
    var pending by remember { mutableStateOf<Job?>(null) }
    val scope = rememberCoroutineScope()
    val scroll = rememberScrollState()
    val transformedCache = remember {
        object {
            var annotated: AnnotatedString? = null
            var transformation: VisualTransformation? = null
            var result: TransformedText? = null
        }
    }
    /**
     * The selection with [style] (a [FormatStyle] bit) toggled through the shared toolbar logic, or null when it
     * can't be formatted without changing its text or a link, or would pass the 4,000-character limit.
     */
    fun formatted(style: Int) = toggleFormat(value.text, value.selection.min, value.selection.max, style)
    fun format(style: Int) {
        if (!enabled || readOnly || value.composition != null) return
        val result = formatted(style) ?: return
        history.remember(result.text)
        onValueChange(TextFieldValue(result.text, TextRange(result.start, result.end)))
    }
    val currentRanges by rememberUpdatedState(ranges)
    val currentAnnotated by rememberUpdatedState(value.annotatedString)
    val currentTransformation by rememberUpdatedState(visualTransformation)
    LaunchedEffect(scroll.value, enabled) { pending?.cancel(); name = null }
    LaunchedEffect(value.text) { pending?.cancel(); name = null }
    LaunchedEffect(focused) { if (!focused) { pending?.cancel(); name = null } }
    DisposableEffect(Unit) { onDispose { pending?.cancel() } }
    fun at(point: Offset): Triple<Int, Int, String>? {
        val activeRanges = currentRanges
        if (activeRanges.isEmpty()) return null
        val result = layout ?: return null
        val annotated = currentAnnotated
        val transformation = currentTransformation
        val t = if (transformedCache.annotated == annotated && transformedCache.transformation == transformation) {
            transformedCache.result!!
        } else {
            transformation.filter(annotated).also {
                transformedCache.annotated = annotated
                transformedCache.transformation = transformation
                transformedCache.result = it
            }
        }
        if (result.layoutInput.text.text != t.text.text) return null
        return activeRanges.firstOrNull { range ->
            (range.first until range.second).any {
                result.getBoundingBox(t.offsetMapping.originalToTransformed(it)).contains(point)
            }
        }
    }
    CompositionLocalProvider(androidx.compose.ui.platform.LocalClipboard provides visibleClipboard) {
    BasicTextField(
        value, { next ->
            if (next.text != value.text) {
                pending?.cancel()
                pending = null
                name = null
            }
            // Never rewrite a live IME composition. Normal edits discard only delimiters
            // that were previously hidden and are no longer valid after the edit.
            if (next.composition != null || value.composition != null) onValueChange(next)
            else {
                if (value !== emitted[0]) history.endTyping()
                val repaired = history.edit(value.text,
                    chat.caper.android.data.FormatSelection(next.text, next.selection.start, next.selection.end), restoringHistory)
                val emit = if (repaired == chat.caper.android.data.FormatSelection(next.text, next.selection.start, next.selection.end)) next else TextFieldValue(repaired.text, TextRange(repaired.start, repaired.end))
                emitted[0] = emit
                onValueChange(emit)
            }
            restoringHistory = false
        }, modifier.onPreviewKeyEvent { event ->
            if (event.type == KeyEventType.KeyDown) {
                restoringHistory = (event.isCtrlPressed || event.isMetaPressed) && (event.key == Key.Z || event.key == Key.Y)
            }
            // As web's textarea, a hardware Tab moves focus (Shift+Tab back) instead of typing
            // a tab; an open suggestion list takes Tab before it reaches here.
            if (event.key == Key.Tab && !event.isCtrlPressed && !event.isAltPressed && !event.isMetaPressed) {
                if (event.type == KeyEventType.KeyDown) {
                    focusManager.moveFocus(if (event.isShiftPressed) FocusDirection.Previous else FocusDirection.Next)
                }
                true
            } else if (enabled && !readOnly && event.type == KeyEventType.KeyDown && (event.isCtrlPressed || event.isMetaPressed) && !event.isAltPressed && !event.isShiftPressed) {
                when (event.key) {
                    Key.B -> { format(FormatStyle.BOLD); true }
                    Key.I -> { format(FormatStyle.ITALIC); true }
                    Key.U -> { format(FormatStyle.UNDERLINE); true }
                    Key.E -> { format(FormatStyle.CODE); true }
                    else -> false
                }
            } else false
        }.defaultMinSize(OutlinedTextFieldDefaults.MinWidth, OutlinedTextFieldDefaults.MinHeight),
        enabled = enabled, readOnly = readOnly, textStyle = style, interactionSource = interaction,
        cursorBrush = SolidColor(colors.cursorColor), visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions, keyboardActions = keyboardActions,
        // Scroll the inner text, keeping both icon sockets stationary. Pointer coordinates
        // then follow the same scrolled text that supplied the glyph bounds.
        onTextLayout = { layout = it },
        decorationBox = { inner ->
            // One frame (border, focus colour, fill) around the text row and anything [below] it.
            val container = @Composable {
                OutlinedTextFieldDefaults.Container(enabled, false, interaction, colors = colors, shape = shape)
            }
            // Box and Column measure children from zero width, so pass the field's width on explicitly;
            // otherwise the frame shrinks to the placeholder until the text is long.
            Box(Modifier.fillMaxWidth()) {
                if (below != null) Box(Modifier.matchParentSize()) { container() }
                Column(Modifier.fillMaxWidth()) {
                    Box(Modifier.fillMaxWidth(), propagateMinConstraints = true) { OutlinedTextFieldDefaults.DecorationBox(
                        value = value.text, innerTextField = {
                            Box(Modifier.heightIn(max = textHeight).verticalScroll(scroll)) {
                                Box(Modifier.pointerInput(enabled) {
                                    var target: Triple<Int, Int, String>? = null
                                    var origin: Offset? = null
                                    fun hide() { pending?.cancel(); name = null; target = null }
                                    fun inspect(point: Offset, wait: Long) {
                                        val next = if (enabled) at(point) else null
                                        if (next == target) return
                                        hide(); target = next
                                        if (next != null) pending = scope.launch {
                                            delay(wait); anchor = point; name = next.third
                                        }
                                    }
                                    try {
                                        awaitPointerEventScope {
                                            while (true) {
                                                val event = awaitPointerEvent(PointerEventPass.Initial)
                                                val pointer = event.changes.firstOrNull() ?: continue
                                                when {
                                                    event.type == PointerEventType.Exit -> hide()
                                                    pointer.type == PointerType.Mouse && !pointer.pressed -> inspect(pointer.position, 400)
                                                    event.type == PointerEventType.Press -> { hide(); origin = pointer.position; inspect(pointer.position, 500) }
                                                    event.changes.size > 1 || origin?.let { (pointer.position - it).getDistance() > viewConfiguration.touchSlop } == true -> hide()
                                                    event.type == PointerEventType.Release -> {
                                                        pending?.cancel(); origin = null
                                                        if (name != null) pending = scope.launch { delay(1500); hide() } else hide()
                                                    }
                                                }
                                            }
                                        }
                                    } finally { hide() }
                                }) {
                                    Column {
                                        Box(Modifier.draftLinkPills { layout }) { inner() }
                                        val showFormat = enabled && !readOnly && focused && value.composition == null && !value.selection.collapsed
                                        val still = reducedMotion()
                                        val lastMasks = remember { IntArray(2) }
                                        val currentMasks = remember(showFormat, value.text, value.selection.min, value.selection.max) {
                                            if (!showFormat) null
                                            else {
                                                val styleMask = selectionStyles(value.text, value.selection.min, value.selection.max)
                                                var allowedMask = 0
                                                for (bit in FORMAT_STYLE_BITS) {
                                                    if (toggleFormat(value.text, value.selection.min, value.selection.max, bit) != null) {
                                                        allowedMask = allowedMask or bit
                                                    }
                                                }
                                                styleMask to allowedMask
                                            }
                                        }
                                        SideEffect {
                                            if (currentMasks != null) {
                                                lastMasks[0] = currentMasks.first
                                                lastMasks[1] = currentMasks.second
                                            }
                                        }
                                        AnimatedVisibility(
                                            visible = showFormat,
                                            enter = if (still) EnterTransition.None else
                                                expandVertically(tween(MOTION_BASE, easing = FormatEnterEase), Alignment.Top) +
                                                    fadeIn(tween(MOTION_BASE, easing = FormatEnterEase)) +
                                                    scaleIn(tween(MOTION_BASE, easing = FormatEnterEase), initialScale = 0.95f, transformOrigin = TransformOrigin(0.5f, 0f)),
                                            exit = if (still) ExitTransition.None else
                                                shrinkVertically(tween(MOTION_FAST, easing = FormatExitEase), Alignment.Top) +
                                                    fadeOut(tween(MOTION_FAST, easing = FormatExitEase)) +
                                                    scaleOut(tween(MOTION_FAST, easing = FormatExitEase), targetScale = 0.96f, transformOrigin = TransformOrigin(0.5f, 0f)),
                                        ) {
                                            Surface(Modifier.padding(top = 6.dp), color = Surface, shape = PopoverShape) {
                                                // Eight buttons can outgrow a narrow composer: scroll rather than squeeze them.
                                                Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                                                    val styles = currentMasks?.first ?: lastMasks[0]
                                                    val allowedMask = currentMasks?.second ?: lastMasks[1]
                                                    // Pressed when some of the selection already has the style; unavailable when formatting
                                                    // would change its text or split a link (web).
                                                    @Composable fun StyleButton(style: Int, label: String, icon: Int) {
                                                        val allowed = allowedMask and style != 0
                                                        val pressed = styles and style != 0
                                                        TextButton({ if (showFormat) format(style) }, enabled = allowed, modifier = Modifier.size(48.dp).focusProperties { canFocus = false }
                                                            .background(if (pressed) TerracottaWash else Color.Transparent).semantics {
                                                                contentDescription = label
                                                                selected = pressed
                                                                if (!allowed) stateDescription = "This selection cannot be formatted without changing its text or link"
                                                            },
                                                            shape = RectangleShape, contentPadding = PaddingValues(0.dp), colors = ButtonDefaults.textButtonColors(contentColor = Text)) {
                                                            Icon(painterResource(icon), null, Modifier.size(17.dp))
                                                        }
                                                    }
                                                    StyleButton(FormatStyle.BOLD, "Bold", R.drawable.lucide_bold)
                                                    StyleButton(FormatStyle.ITALIC, "Italic", R.drawable.lucide_italic)
                                                    StyleButton(FormatStyle.UNDERLINE, "Underline", R.drawable.lucide_underline)
                                                    StyleButton(FormatStyle.STRIKETHROUGH, "Strikethrough", R.drawable.lucide_strikethrough)
                                                    StyleButton(FormatStyle.CODE, "Code", R.drawable.lucide_code)
                                                    StyleButton(FormatStyle.CODE_BLOCK, "Code block", R.drawable.lucide_square_code)
                                                    Spacer(Modifier.width(12.dp)) // As Discord: a gap between inline styles and Quote/Spoiler.
                                                    StyleButton(FormatStyle.QUOTE, "Quote", R.drawable.lucide_text_quote)
                                                    StyleButton(FormatStyle.SPOILER, "Spoiler", R.drawable.lucide_eye_off)
                                                }
                                            }
                                        }
                                    }
                                    name?.let { label ->
                                        Popup(alignment = Alignment.TopStart, offset = IntOffset(anchor.x.roundToInt(), anchor.y.roundToInt() - with(density) { 42.dp.roundToPx() })) {
                                            Surface(Modifier.entrance(MOTION_FAST, dy = 4.dp), color = Blackout, contentColor = Text, shape = ItemShape, border = BorderStroke(1.dp, Border)) {
                                                Text(":$label:", Modifier.padding(horizontal = 9.dp, vertical = 7.dp).widthIn(max = 260.dp), style = MaterialTheme.typography.labelMedium)
                                            }
                                        }
                                    }
                                }
                            }
                        }, enabled = enabled, singleLine = false, visualTransformation = visualTransformation,
                        interactionSource = interaction, placeholder = placeholder, leadingIcon = leadingIcon, trailingIcon = trailingIcon,
                        contentPadding = OutlinedTextFieldDefaults.contentPadding(start = if (leadingIcon != null) 12.dp else 16.dp),
                        colors = colors, container = { if (below == null) container() },
                    ) }
                    below?.invoke()
                }
            }
        },
    )
    }
}
