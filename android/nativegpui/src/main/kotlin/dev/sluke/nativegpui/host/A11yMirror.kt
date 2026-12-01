package dev.sluke.nativegpui.host

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.editableText
import androidx.compose.ui.semantics.focused
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setText
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.A11yAction
import dev.sluke.nativegpui.bridge.A11yRole
import dev.sluke.nativegpui.bridge.A11yState

/**
 * GPUI's accessibility nodes as invisible Compose semantics at their bounds, in the order Rust
 * wrote them, the hosted controls among them ([ControlHost.mirrorOrder]). The boxes take no
 * touches; actions go back to GPUI as AccessKit requests.
 */
@Composable
internal fun A11yMirror(host: ControlHost) {
    host.mirror.forEachIndexed { at, item ->
        if (item is MirrorItem.Node) key(item.id) { MirrorNode(item, at, host) }
    }
}

@Composable
private fun MirrorNode(node: MirrorItem.Node, at: Int, host: ControlHost) {
    Box(
        Modifier
            .offset(node.x.dp, node.y.dp)
            .size(node.width.dp, node.height.dp)
            .semantics {
                traversalIndex = at.toFloat()
                describe(node, host)
            },
    )
}

private fun androidx.compose.ui.semantics.SemanticsPropertyReceiver.describe(
    node: MirrorItem.Node,
    host: ControlHost,
) {
    val name = node.name
    when (node.role) {
        A11yRole.TEXT, A11yRole.HEADING, A11yRole.UNKNOWN, A11yRole.GROUP, A11yRole.LIST_ITEM ->
            if (name.isNotEmpty()) text = AnnotatedString(name)
        A11yRole.TEXT_FIELD -> {
            if (name.isNotEmpty()) contentDescription = name
            editableText = AnnotatedString(node.value)
        }
        else -> if (name.isNotEmpty()) contentDescription = name
    }
    if (node.value.isNotEmpty() && node.role != A11yRole.TEXT_FIELD) stateDescription = node.value
    when (node.role) {
        A11yRole.HEADING -> heading()
        A11yRole.BUTTON, A11yRole.LINK -> role = Role.Button
        A11yRole.CHECKBOX -> role = Role.Checkbox
        A11yRole.SWITCH -> role = Role.Switch
        A11yRole.RADIO_BUTTON -> role = Role.RadioButton
        A11yRole.IMAGE -> role = Role.Image
        A11yRole.TAB -> role = Role.Tab
        A11yRole.COMBO_BOX -> role = Role.DropdownList
    }
    val states = node.states
    when {
        states and A11yState.MIXED != 0 -> toggleableState = ToggleableState.Indeterminate
        states and A11yState.CHECKED != 0 -> toggleableState = ToggleableState.On
        node.role == A11yRole.CHECKBOX || node.role == A11yRole.SWITCH -> toggleableState = ToggleableState.Off
    }
    if (states and A11yState.SELECTED != 0) selected = true
    if (states and A11yState.DISABLED != 0) disabled()
    if (states and A11yState.FOCUSED != 0) focused = true
    val actions = node.actions
    if (actions and A11yAction.CLICK != 0) {
        onClick {
            host.a11yAction(node.id, A11yAction.CLICK)
            true
        }
    }
    if (actions and A11yAction.SET_TEXT != 0) {
        setText { text ->
            host.a11yAction(node.id, A11yAction.SET_TEXT, text.text)
            true
        }
    }
}
