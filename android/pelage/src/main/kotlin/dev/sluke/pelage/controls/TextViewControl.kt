package dev.sluke.pelage.controls

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode

/** Text view logic, kept pure for tests. */
internal object TextViews {
    const val MIN_LINES = 1
    const val MAX_LINES = 40

    /** The visible lines Rust sent, held to the range it allows. */
    fun lines(sent: Int): Int = sent.coerceIn(MIN_LINES, MAX_LINES)
}

/**
 * `native_text_view`: an outlined text field with multi-line limits, as tall as its lines and
 * scrolling past them. Text flows as a text field's does ([TextFieldControl]): each edit is
 * reported with a generation, and text from Rust applies only when it answers the newest edit.
 * Return starts a line, so the keyboard shows no action.
 */
@Composable
internal fun TextViewControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val state = remember(node) { TextFieldState(node.string(Prop.TEXT).orEmpty()) }
    var reported by remember(node) { mutableLongStateOf(0L) }
    val known = remember(node) { arrayOf(state.text.toString()) }
    val incoming = node.string(Prop.TEXT)
    val incomingGeneration = node.props[Prop.TEXT_GENERATION] as? Long ?: 0L
    LaunchedEffect(incoming, incomingGeneration) {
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

    val lines = TextViews.lines(node.int(Prop.LINES, 4))
    val label = node.label()
    val placeholder = node.string(Prop.PLACEHOLDER)?.takeIf { it.isNotEmpty() }
    Box(modifier) {
        OutlinedTextField(
            state = state,
            modifier = Modifier
                .fillMaxSize()
                .focusRequester(focus)
                .semantics { if (label != null) contentDescription = label },
            enabled = node.enabled(),
            readOnly = !node.bool(Prop.EDITABLE, true),
            textStyle = fieldTextStyle(
                MaterialTheme.typography,
                node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR),
                node.float(Prop.FONT_SIZE),
            ),
            placeholder = placeholder?.let { { Text(it) } },
            isError = node.bool(Prop.IS_ERROR, false),
            lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = lines, maxHeightInLines = lines),
        )
    }
}
