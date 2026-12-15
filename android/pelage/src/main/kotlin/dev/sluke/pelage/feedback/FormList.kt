@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalMaterial3Api::class)

package dev.sluke.pelage.feedback

import android.os.Build
import android.view.HapticFeedbackConstants
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.controls.Haptics
import dev.sluke.pelage.controls.Icons
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import dev.sluke.pelage.host.NodeContent
import kotlin.math.roundToInt

/** `rules::RowStyle` in the Rust realizer. */
private object RowStyle {
    const val PLAIN = 0
    const val SWITCH = 1
    const val POPUP = 2
    const val ENTRY = 3
    const val SECURE_ENTRY = 4
    const val EXPANDER = 5
    const val BUTTON = 6
    const val CHOICE = 7
}

/** The channel an expander row reports toggles on; values go on channel 0. */
private const val EXPAND = 3

/** A section's first and last rows keep this much from the next group, as Settings spaces them. */
private val SectionGap = 16.dp

/** Children of [node] in stacking order, each out of the clip the host wraps it in. */
private fun ordered(node: ControlNode): List<ControlNode> =
    node.children.sortedBy { it.z }.map { clip -> clip.children.firstOrNull() ?: clip }

/**
 * `native_form`: a `LazyColumn` in Android 16 Settings' shape that scrolls natively. Sections
 * are groups of Material 3 Expressive segmented list items: large corners outside, small ones
 * between rows, 2 dp apart, with the title in the primary colour above and the description
 * below. Under a top app bar it collapses the bar as it scrolls and grows into the room the bar
 * gives up. Its bottom keeps clear of the navigation bar.
 */
@Composable
internal fun FormListControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val sections = ordered(node).filter { it.kind == Kind.FORM_SECTION }
    // The form's frame then starts at the window's top, its list `VALUE` dp below that.
    val inset = node.props[Prop.VALUE] as? Double
    val underBar = inset != null && TopBars.shown(host)
    val bar = TopBars.state(host)
    val behavior = TopBars.behavior(host)
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(modifier) {
        LazyColumn(
            modifier = Modifier
                .below(
                    with(LocalDensity.current) { (inset ?: 0.0).toFloat().dp.toPx() },
                    if (underBar) -bar.heightOffset else 0f,
                )
                .background(MaterialTheme.colorScheme.surfaceContainer)
                .then(if (underBar) Modifier.nestedScroll(behavior.nestedScrollConnection) else Modifier),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = bottom + 24.dp),
        ) {
            for (section in sections) section(section, host)
        }
    }
}

/**
 * Places the list [inset] px down the frame, raised by the [rise] px a collapsing top app bar
 * gave up, and as tall as the rest of the frame.
 */
private fun Modifier.below(inset: Float, rise: Float): Modifier = layout { measurable, constraints ->
    val top = (inset - rise.coerceAtLeast(0f)).roundToInt().coerceIn(0, constraints.maxHeight)
    val height = constraints.maxHeight - top
    val placeable = measurable.measure(constraints.copy(minHeight = height, maxHeight = height))
    layout(constraints.maxWidth, constraints.maxHeight) { placeable.place(0, top) }
}

private fun LazyListScope.section(section: ControlNode, host: ControlHost) {
    val title = section.string(Prop.TITLE)
    val description = section.string(Prop.DESCRIPTION)
    val rows = visibleRows(section)
    if (title != null) {
        item(key = "title-${section.id}", contentType = "title") {
            Text(
                title,
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .animateItem()
                    .padding(start = 16.dp, top = 16.dp, bottom = 8.dp)
                    .semantics { heading() },
            )
        }
    }
    rows.forEachIndexed { index, row ->
        item(key = row.id, contentType = "row") {
            Column(Modifier.animateItem()) {
                FormRow(row, index, rows.size, host)
                if (index < rows.lastIndex) Spacer(Modifier.height(ListItemDefaults.SegmentedGap))
            }
        }
    }
    item(key = "footer-${section.id}", contentType = "footer") {
        Box(Modifier.animateItem()) {
            if (description != null) {
                Text(
                    description,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = SectionGap),
                )
            } else {
                Spacer(Modifier.height(SectionGap))
            }
        }
    }
}

/** A section's rows with the rows of open expanders after them, depth first. */
private fun visibleRows(section: ControlNode): List<ControlNode> {
    val out = ArrayList<ControlNode>()
    fun walk(parent: ControlNode) {
        for (row in ordered(parent).filter { it.kind == Kind.FORM_ROW }) {
            out.add(row)
            if (row.int(Prop.ROW_STYLE, 0) == RowStyle.EXPANDER && row.bool(Prop.EXPANDED, false)) walk(row)
        }
    }
    walk(section)
    return out
}

@Composable
private fun FormRow(row: ControlNode, index: Int, count: Int, host: ControlHost) {
    val shape = ListItemDefaults.segmentedShapes(index, count).shape
    SwipeRow(row, host, shape, row.bool(Prop.ENABLED, true)) { FormRowItem(row, index, count, host) }
}

@Composable
private fun FormRowItem(row: ControlNode, index: Int, count: Int, host: ControlHost) {
    val style = row.int(Prop.ROW_STYLE, RowStyle.PLAIN)
    val title = row.string(Prop.TITLE).orEmpty()
    val subtitle = row.string(Prop.SUBTITLE)
    val enabled = row.bool(Prop.ENABLED, true)
    val destructive = row.bool(Prop.DESTRUCTIVE, false)
    val colors = MaterialTheme.colorScheme
    val view = LocalView.current
    val shapes = ListItemDefaults.segmentedShapes(index, count)
    val itemColors = ListItemDefaults.segmentedColors(containerColor = colors.surfaceBright)
    val headlineColor = when {
        destructive -> colors.error
        style == RowStyle.BUTTON -> colors.primary
        else -> Color.Unspecified
    }
    val headline: @Composable () -> Unit = {
        Text(
            title,
            color = headlineColor,
            textAlign = if (style == RowStyle.BUTTON) TextAlign.Center else null,
            modifier = if (style == RowStyle.BUTTON) Modifier.fillMaxWidth() else Modifier,
        )
    }
    val supporting: (@Composable () -> Unit)? = subtitle?.let { { Text(it) } }
    var editing by rememberSaveable(row.id) { mutableStateOf(false) }

    when (style) {
        RowStyle.SWITCH -> {
            val on = row.bool(Prop.ON, false)
            SegmentedListItem(
                onClick = {
                    val next = !on
                    row.props[Prop.ON] = next
                    view.performHapticFeedback(toggleHaptic(next))
                    host.sendBool(row, next)
                },
                shapes = shapes,
                colors = itemColors,
                enabled = enabled,
                modifier = Modifier.semantics {
                    role = Role.Switch
                    toggleableState = ToggleableState(on)
                },
                supportingContent = supporting,
                trailingContent = {
                    Switch(
                        checked = on,
                        onCheckedChange = null,
                        enabled = enabled,
                        modifier = Modifier.clearAndSetSemantics {},
                        thumbContent = if (on) {
                            { Icon(Icons.Check, null, Modifier.size(SwitchDefaults.IconSize)) }
                        } else {
                            null
                        },
                    )
                },
                content = headline,
            )
        }

        RowStyle.POPUP -> {
            @Suppress("UNCHECKED_CAST")
            val items = row.props[Prop.ITEMS] as? List<String> ?: emptyList()
            val selected = row.int(Prop.SELECTED_INDEX, -1)
            SegmentedListItem(
                onClick = { editing = true },
                shapes = shapes,
                colors = itemColors,
                enabled = enabled && items.isNotEmpty(),
                supportingContent = { Text(items.getOrNull(selected) ?: subtitle.orEmpty()) },
                content = headline,
            )
            if (editing) {
                ChoiceDialog(title, items, selected, onDismiss = { editing = false }) { picked ->
                    editing = false
                    if (picked != selected) {
                        row.props[Prop.SELECTED_INDEX] = picked
                        host.sendInt(row, picked.toLong())
                    }
                }
            }
        }

        RowStyle.ENTRY, RowStyle.SECURE_ENTRY -> {
            val secure = style == RowStyle.SECURE_ENTRY
            val text = row.string(Prop.TEXT).orEmpty()
            val shown = when {
                text.isEmpty() -> subtitle ?: "Not set"
                secure -> "•".repeat(text.length.coerceAtMost(12))
                else -> text
            }
            SegmentedListItem(
                onClick = { editing = true },
                shapes = shapes,
                colors = itemColors,
                enabled = enabled,
                supportingContent = { Text(shown) },
                content = headline,
            )
            if (editing) {
                EntryDialog(title, text, secure, onDismiss = { editing = false }) { edited ->
                    editing = false
                    if (edited != text) {
                        row.props[Prop.TEXT] = edited
                        host.sendText(row, edited)
                    }
                }
            }
        }

        RowStyle.EXPANDER -> {
            val expanded = row.bool(Prop.EXPANDED, false)
            val turn by animateFloatAsState(
                if (expanded) 180f else 0f,
                MaterialTheme.motionScheme.defaultSpatialSpec(),
                label = "expander",
            )
            SegmentedListItem(
                onClick = {
                    row.props[Prop.EXPANDED] = !expanded
                    host.sendBool(row, !expanded, EXPAND)
                },
                shapes = shapes,
                colors = itemColors,
                enabled = enabled,
                modifier = Modifier.semantics {
                    stateDescription = if (expanded) "Expanded" else "Collapsed"
                },
                supportingContent = supporting,
                trailingContent = { Icon(FeedbackIcons.ExpandMore, null, Modifier.rotate(turn)) },
                content = headline,
            )
        }

        RowStyle.CHOICE -> {
            val chosen = row.bool(Prop.ON, false)
            SegmentedListItem(
                onClick = {
                    Haptics.tick(view)
                    host.sendTap(row)
                },
                shapes = shapes,
                colors = itemColors,
                enabled = enabled,
                modifier = Modifier.semantics {
                    role = Role.RadioButton
                    selected = chosen
                },
                supportingContent = supporting,
                trailingContent = if (chosen) {
                    { Icon(Icons.Check, null, tint = colors.primary) }
                } else {
                    null
                },
                content = headline,
            )
        }

        RowStyle.BUTTON -> SegmentedListItem(
            onClick = { host.sendTap(row) },
            shapes = shapes,
            colors = itemColors,
            enabled = enabled,
            modifier = Modifier.semantics { role = Role.Button },
            supportingContent = supporting,
            content = headline,
        )

        else -> {
            val control = row.children.sortedBy { it.z }.firstOrNull { clip ->
                clip.children.firstOrNull()?.kind != Kind.FORM_ROW && clip.kind != Kind.FORM_ROW
            }
            val activatable = row.bool(Prop.ACTIVATABLE, false)
            val trailing: (@Composable () -> Unit)? = when {
                control != null -> {
                    {
                        // The control's position is where GPUI put it inside the row's content,
                        // after anything GPUI drew before it, which never shows here: the slot
                        // holds the control alone.
                        Box(Modifier.size(control.width.dp, control.height.dp)) {
                            NodeContent(control, host, atOrigin = true)
                        }
                    }
                }
                activatable -> {
                    { Icon(FeedbackIcons.ChevronRight, null) }
                }
                else -> null
            }
            if (activatable) {
                SegmentedListItem(
                    onClick = { host.sendTap(row) },
                    shapes = shapes,
                    colors = itemColors,
                    enabled = enabled,
                    supportingContent = supporting,
                    trailingContent = trailing,
                    content = headline,
                )
            } else {
                SegmentedListItem(
                    shapes = shapes,
                    colors = itemColors,
                    enabled = enabled,
                    supportingContent = supporting,
                    trailingContent = trailing,
                    content = headline,
                )
            }
        }
    }
}

/** A pop-up row's choices as Settings shows a list preference: a dialog of radio buttons. */
@Composable
private fun ChoiceDialog(
    title: String,
    items: List<String>,
    selected: Int,
    onDismiss: () -> Unit,
    onPick: (Int) -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                items.forEachIndexed { index, item ->
                    SegmentedChoice(item, index == selected) { onPick(index) }
                }
            }
        },
        confirmButton = {},
        dismissButton = {
            TextButton(onClick = onDismiss, shapes = ButtonDefaults.shapes()) { Text("Cancel") }
        },
    )
}

@Composable
private fun SegmentedChoice(label: String, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .height(56.dp)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Text(label, Modifier.padding(start = 16.dp), style = MaterialTheme.typography.bodyLarge)
    }
}

/** An entry row's text, edited as Settings edits text: in a dialog, applied with OK. */
@Composable
private fun EntryDialog(
    title: String,
    text: String,
    secure: Boolean,
    onDismiss: () -> Unit,
    onApply: (String) -> Unit,
) {
    var value by rememberSaveable { mutableStateOf(text) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                singleLine = true,
                visualTransformation = if (secure) {
                    PasswordVisualTransformation()
                } else {
                    VisualTransformation.None
                },
                keyboardOptions = if (secure) {
                    KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false)
                } else {
                    KeyboardOptions.Default
                },
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = {
            TextButton(onClick = { onApply(value) }, shapes = ButtonDefaults.shapes()) { Text("OK") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, shapes = ButtonDefaults.shapes()) { Text("Cancel") }
        },
    )
}

private fun toggleHaptic(on: Boolean): Int =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        if (on) HapticFeedbackConstants.TOGGLE_ON else HapticFeedbackConstants.TOGGLE_OFF
    } else {
        HapticFeedbackConstants.CONTEXT_CLICK
    }
