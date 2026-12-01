package dev.sluke.nativegpui.controls

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** `CHECKED` on the wire: 0 off, 1 on, 2 mixed. */
internal object Checked {
    const val OFF = 0
    const val ON = 1
    const val MIXED = 2

    fun state(value: Int): ToggleableState =
        when (value) {
            ON -> ToggleableState.On
            MIXED -> ToggleableState.Indeterminate
            else -> ToggleableState.Off
        }

    /** A tap: mixed and off turn on, on turns off, as Material's tri-state checkbox does. */
    fun next(value: Int): Int = if (value == ON) OFF else ON
}

/**
 * `native_checkbox`: Material's checkbox, the tri-state one while mixed is allowed, and its title
 * beside it; the whole row toggles (Material's pattern), so the touch target is the row.
 */
@Composable
internal fun CheckboxControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val value = node.int(Prop.CHECKED, Checked.OFF)
    val enabled = node.enabled()
    val view = LocalView.current
    val tap = {
        val next = Checked.next(value)
        node.props[Prop.CHECKED] = next
        Haptics.toggle(view, next == Checked.ON)
        host.sendInt(node, next.toLong())
    }
    TitledRow(
        node,
        modifier.triStateToggleable(Checked.state(value), enabled = enabled, role = Role.Checkbox, onClick = tap),
    ) {
        if (node.bool(Prop.ALLOWS_MIXED, false)) {
            TriStateCheckbox(Checked.state(value), onClick = null, enabled = enabled)
        } else {
            Checkbox(value == Checked.ON, onCheckedChange = null, enabled = enabled)
        }
    }
}

/** `native_radio`: Material's radio button and its title, the row selectable. */
@Composable
internal fun RadioControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val selected = node.bool(Prop.ON, false)
    val enabled = node.enabled()
    val view = LocalView.current
    val tap = {
        if (!selected) {
            node.props[Prop.ON] = true
            Haptics.tick(view)
        }
        host.sendBool(node, true)
    }
    TitledRow(node, modifier.selectable(selected, enabled = enabled, role = Role.RadioButton, onClick = tap)) {
        RadioButton(selected, onClick = null, enabled = enabled)
    }
}

@Composable
private fun TitledRow(node: ControlNode, modifier: Modifier, control: @Composable () -> Unit) {
    val title = node.string(Prop.TITLE).orEmpty()
    Row(
        modifier.fillMaxSize().described(node.label()),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Start,
    ) {
        // The 24 dp box (20 dp and its padding) centred in a 48 dp touch target.
        Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) { control() }
        if (title.isNotEmpty()) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (node.enabled()) {
                    MaterialTheme.colorScheme.onSurface
                } else {
                    MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
                },
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(end = 12.dp),
            )
        }
    }
}
