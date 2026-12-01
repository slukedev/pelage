@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.controls

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.ToggleButtonShapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** Rust's `TrackingMode` ordinals. */
internal object Tracking {
    const val SELECT_ONE = 0
    const val SELECT_ANY = 1
    const val MOMENTARY = 2
}

/**
 * `native_segmented`: Material 3 Expressive's connected button group. Segments are toggle
 * buttons sharing the group's outer corners; the pressed one morphs, the checked one rounds
 * fully, both on the theme's spatial spring. Picking plays the segment tick. `SelectAny` keeps
 * its checked set here, as AppKit keeps it in the control; `Momentary` checks nothing.
 */
@Composable
internal fun SegmentedControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val items = node.strings(Prop.ITEMS)
    val symbols = node.strings(Prop.SYMBOLS)
    val count = maxOf(items.size, symbols.size)
    val mode = node.int(Prop.TRACKING_MODE, Tracking.SELECT_ONE)
    val selected = node.int(Prop.SELECTED_INDEX, -1)
    val enabled = node.enabled()
    val segmentsEnabled = node.bools(Prop.SEGMENTS_ENABLED)
    var many by remember(node) { mutableStateOf(setOf(selected)) }
    val view = LocalView.current
    Row(
        modifier.described(node.label()),
        horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (index in 0 until count) {
            val checked = when (mode) {
                Tracking.SELECT_ONE -> selected == index
                Tracking.SELECT_ANY -> index in many
                else -> false
            }
            val title = items.getOrNull(index).orEmpty()
            val symbol = symbols.getOrNull(index)?.takeIf { Symbols.has(it) }
            ToggleButton(
                checked = checked,
                onCheckedChange = {
                    when (mode) {
                        Tracking.SELECT_ONE -> node.props[Prop.SELECTED_INDEX] = index
                        Tracking.SELECT_ANY -> many = if (index in many) many - index else many + index
                    }
                    Haptics.tick(view)
                    host.sendInt(node, index.toLong())
                },
                modifier = Modifier.weight(1f).semantics {
                    role = when (mode) {
                        Tracking.SELECT_ONE -> Role.RadioButton
                        Tracking.SELECT_ANY -> Role.Checkbox
                        else -> Role.Button
                    }
                    if (symbol != null && title.isNotEmpty()) contentDescription = title
                },
                enabled = enabled && segmentsEnabled?.getOrNull(index) != false,
                shapes = segmentShapes(index, count),
            ) {
                if (symbol != null) {
                    SymbolIcon(symbol, ToggleButtonDefaults.IconSize)
                } else {
                    Text(
                        title,
                        style = MaterialTheme.typography.labelLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.fillMaxWidth(),
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                    )
                }
            }
        }
    }
}

@Composable
private fun segmentShapes(index: Int, count: Int): ToggleButtonShapes =
    when {
        count == 1 -> ToggleButtonDefaults.shapesFor(ButtonDefaults.MinHeight)
        index == 0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
        index == count - 1 -> ButtonGroupDefaults.connectedTrailingButtonShapes()
        else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
    }
