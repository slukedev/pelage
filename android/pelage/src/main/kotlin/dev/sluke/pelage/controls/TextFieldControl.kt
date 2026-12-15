@file:OptIn(ExperimentalMaterial3Api::class)

package dev.sluke.pelage.controls

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode

/** Rust's field event channels (`text_field.rs`). */
internal object FieldChannel {
    const val EDIT = 0
    const val SUBMIT = 1
    const val CANCEL = 2
    const val COMMAND = 3
}

/** Field logic, kept pure for tests. */
internal object Fields {
    /**
     * Whether text Rust sent may replace what the field shows: only when Rust has seen every
     * edit the field reported (`generation` is the last one Rust saw), so typing in flight is
     * never overwritten. Rust sends the app's answer to newer typing next.
     */
    fun applies(rustGeneration: Long, reported: Long): Boolean = rustGeneration >= reported

    /** The macOS command a hardware key stands for, as `on_command` names them. */
    fun command(key: Key, shift: Boolean, atStart: Boolean, atEnd: Boolean): String? =
        when (key) {
            Key.DirectionUp -> "moveUp:"
            Key.DirectionDown -> "moveDown:"
            Key.Tab -> if (shift) "insertBacktab:" else "insertTab:"
            Key.Escape -> "cancelOperation:"
            Key.DirectionRight -> if (atEnd) "moveRight:" else null
            Key.DirectionLeft -> if (atStart) "moveLeft:" else null
            else -> null
        }
}

/**
 * `native_text_field` and its secure, search and combo box kinds on Compose's state-based
 * `TextFieldState`: no recomposition per keystroke. Each edit is reported with a generation;
 * text from Rust applies only when it answers the newest edit ([Fields.applies]). The IME action
 * submits, then moves focus to the next hosted field (`FOCUS_NEXT`) or hides the keyboard.
 */
@Composable
internal fun TextFieldControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val state = remember(node) { TextFieldState(node.string(Prop.TEXT).orEmpty()) }
    // Last edit reported, and the text last known to both sides.
    var reported by remember(node) { mutableLongStateOf(0L) }
    val known = remember(node) { arrayOf(state.text.toString()) }
    val incoming = node.string(Prop.TEXT)
    val incomingGeneration = node.props[Prop.TEXT_GENERATION] as? Long ?: 0L
    LaunchedEffect(incoming, incomingGeneration) {
        // A keystroke the text flow below has not reported yet is newer than anything Rust sent.
        val unreported = state.text.toString() != known[0]
        if (incoming != null && !unreported && Fields.applies(incomingGeneration, reported) &&
            incoming != state.text.toString()
        ) {
            known[0] = incoming
            state.setTextAndPlaceCursorAtEnd(incoming)
        }
    }
    LaunchedEffect(state) {
        snapshotFlow { state.text.toString() to state.selection }.collect { (text, selection) ->
            if (text == known[0]) return@collect
            known[0] = text
            reported += 1
            node.props[Prop.TEXT] = text
            host.sendTextEdit(node, reported, selection.min, selection.max, text)
        }
    }

    val focus = remember { FocusRequester() }
    DisposableEffect(node.id) {
        host.registerFocus(node.id, focus)
        onDispose { host.unregisterFocus(node.id, focus) }
    }
    val selection = node.intRange(Prop.SELECTION)
    LaunchedEffect(selection) {
        if (selection != null) {
            focus.requestFocus()
            val length = state.text.length
            state.edit { this.selection = TextRange(selection.first.coerceIn(0, length), selection.last.coerceIn(0, length)) }
        }
    }

    val focusManager = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    val cancel = {
        focusManager.clearFocus()
        host.sendText(node, state.text, FieldChannel.CANCEL)
    }
    BackHandler(enabled = focused) { cancel() }

    val kind = node.kind
    val hasNext = host.hasNext(node.id)
    val imeAction = when {
        kind == Kind.SEARCH_FIELD -> ImeAction.Search
        hasNext -> ImeAction.Next
        else -> ImeAction.Done
    }
    val submit = KeyboardActionHandler {
        host.sendSubmit(node, state.text, FieldChannel.SUBMIT)
        if (!host.focusAfter(node.id)) focusManager.clearFocus()
    }
    val commands = node.strings(Prop.COMMANDS)
    val keys = Modifier.onPreviewKeyEvent { event ->
        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
        val selected = state.selection
        val name = Fields.command(event.key, event.isShiftPressed, selected.max == 0, selected.min == state.text.length)
        when {
            name != null && name in commands -> {
                host.sendCommand(node, name + "\n" + state.text, FieldChannel.COMMAND)
                true
            }
            event.key == Key.Escape -> {
                cancel()
                true
            }
            else -> false
        }
    }
    val label = node.label()
    val field = Modifier
        .fillMaxWidth()
        .focusRequester(focus)
        .onFocusChanged { focused = it.isFocused }
        .then(keys)
        .semantics { if (label != null) contentDescription = label }
    val parts = FieldParts(node, state, imeAction, submit)
    Box(modifier, contentAlignment = Alignment.Center) {
        when (kind) {
            Kind.SECURE_FIELD -> SecureField(parts, field)
            Kind.SEARCH_FIELD -> SearchField(parts, field, host, focusManager)
            Kind.COMBO_BOX -> ComboField(parts, field)
            else -> PlainField(parts, field)
        }
    }
}

private class FieldParts(
    val node: ControlNode,
    val state: TextFieldState,
    val imeAction: ImeAction,
    val submit: KeyboardActionHandler,
)

@Composable
private fun FieldParts.placeholder(): (@Composable () -> Unit)? {
    val text = node.string(Prop.PLACEHOLDER)?.takeIf { it.isNotEmpty() } ?: return null
    val align = LabelAlign.of(node.int(Prop.ALIGN, LabelAlign.NATURAL))
    return { Text(text, Modifier.fillMaxWidth(), maxLines = 1, textAlign = align) }
}

@Composable
private fun FieldParts.style() = fieldTextStyle(
    MaterialTheme.typography,
    node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR),
    node.float(Prop.FONT_SIZE),
)
    .weighted(node.props[Prop.FONT_WEIGHT] as? Int)
    .let { if (node.bool(Prop.TABULAR, false)) it.copy(fontFeatureSettings = "tnum") else it }
    .copy(textAlign = LabelAlign.of(node.int(Prop.ALIGN, LabelAlign.NATURAL)))

@Composable
private fun PlainField(parts: FieldParts, modifier: Modifier) = with(parts) {
    val options = KeyboardOptions(imeAction = imeAction)
    if (node.bool(Prop.BORDERLESS, false)) {
        TextField(
            state = state,
            modifier = modifier,
            enabled = node.enabled(),
            textStyle = style(),
            placeholder = placeholder(),
            isError = node.bool(Prop.IS_ERROR, false),
            keyboardOptions = options,
            onKeyboardAction = submit,
            lineLimits = TextFieldLineLimits.SingleLine,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent,
                unfocusedContainerColor = Color.Transparent,
                disabledContainerColor = Color.Transparent,
                errorContainerColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                disabledIndicatorColor = Color.Transparent,
            ),
        )
    } else {
        OutlinedTextField(
            state = state,
            modifier = modifier,
            enabled = node.enabled(),
            textStyle = style(),
            placeholder = placeholder(),
            isError = node.bool(Prop.IS_ERROR, false),
            keyboardOptions = options,
            onKeyboardAction = submit,
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
}

/**
 * Obscured as typed (the last character briefly shown), no copy or cut, a password keyboard
 * that does not learn, and the password content type so autofill offers saved passwords for
 * this field and nothing else. The eye toggles visibility.
 */
@Composable
private fun SecureField(parts: FieldParts, modifier: Modifier) = with(parts) {
    var visible by remember { mutableStateOf(false) }
    OutlinedSecureTextField(
        state = state,
        modifier = modifier.semantics { contentType = ContentType.Password },
        enabled = node.enabled(),
        textStyle = style(),
        placeholder = placeholder(),
        trailingIcon = {
            IconButton(onClick = { visible = !visible }) {
                SymbolIcon(if (visible) "visibility_off" else "visibility", 24.dp)
            }
        },
        isError = node.bool(Prop.IS_ERROR, false),
        textObfuscationMode = if (visible) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped,
        keyboardOptions = KeyboardOptions(
            imeAction = imeAction,
            keyboardType = KeyboardType.Password,
            autoCorrectEnabled = false,
        ),
        onKeyboardAction = submit,
    )
}

/** A filled, fully rounded field, Material's search bar input: leading search, trailing clear. */
@Composable
private fun SearchField(parts: FieldParts, modifier: Modifier, host: ControlHost, focusManager: FocusManager) = with(parts) {
    val view = LocalView.current
    TextField(
        state = state,
        modifier = modifier,
        enabled = node.enabled(),
        textStyle = style(),
        placeholder = placeholder(),
        leadingIcon = { SymbolIcon("search", 24.dp) },
        trailingIcon = if (state.text.isNotEmpty()) {
            {
                IconButton(onClick = {
                    Haptics.press(view)
                    state.clearText()
                    host.sendSubmit(node, "", FieldChannel.SUBMIT)
                }) { SymbolIcon("close", 24.dp) }
            }
        } else {
            null
        },
        isError = node.bool(Prop.IS_ERROR, false),
        keyboardOptions = KeyboardOptions(imeAction = imeAction),
        onKeyboardAction = {
            host.sendSubmit(node, state.text, FieldChannel.SUBMIT)
            focusManager.clearFocus()
        },
        lineLimits = TextFieldLineLimits.SingleLine,
        shape = MaterialTheme.shapes.extraLarge,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            disabledContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.38f),
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
            disabledIndicatorColor = Color.Transparent,
        ),
    )
}

/** An exposed dropdown menu on an editable field; picking a row replaces the text. */
@Composable
private fun ComboField(parts: FieldParts, modifier: Modifier) = with(parts) {
    var expanded by remember { mutableStateOf(false) }
    val items = node.strings(Prop.ITEMS)
    val view = LocalView.current
    ExposedDropdownMenuBox(expanded = expanded && items.isNotEmpty(), onExpandedChange = { expanded = it }) {
        OutlinedTextField(
            state = state,
            modifier = modifier.menuAnchor(ExposedDropdownMenuAnchorType.PrimaryEditable, node.enabled()),
            enabled = node.enabled(),
            textStyle = style(),
            placeholder = placeholder(),
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            isError = node.bool(Prop.IS_ERROR, false),
            keyboardOptions = KeyboardOptions(imeAction = imeAction),
            onKeyboardAction = submit,
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        ExposedDropdownMenu(expanded = expanded && items.isNotEmpty(), onDismissRequest = { expanded = false }) {
            for (item in items) {
                DropdownMenuItem(
                    text = { Text(item, maxLines = 1) },
                    onClick = {
                        Haptics.tick(view)
                        state.setTextAndPlaceCursorAtEnd(item)
                        expanded = false
                    },
                    contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                )
            }
        }
    }
}
