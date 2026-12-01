package dev.sluke.nativegpui.controls

import android.os.Build
import android.view.HapticFeedbackConstants
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/**
 * `native_switch`: Material's switch with the check in its thumb when on, as Settings shows it.
 * It flips at once on touch, with the toggle haptic, and tells Rust; the app's answer arrives as
 * the `ON` prop and wins.
 */
@Composable
internal fun SwitchControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val checked = node.bool(Prop.ON, false)
    val label = node.string(Prop.ACCESSIBILITY_LABEL)
    val view = LocalView.current
    Box(modifier, contentAlignment = Alignment.Center) {
        Switch(
            checked = checked,
            onCheckedChange = { on ->
                node.props[Prop.ON] = on
                view.performHapticFeedback(toggleHaptic(on))
                host.sendBool(node, on)
            },
            modifier = if (label != null) Modifier.semantics { contentDescription = label } else Modifier,
            thumbContent = if (checked) {
                { Icon(Icons.Check, contentDescription = null, modifier = Modifier.size(SwitchDefaults.IconSize)) }
            } else {
                null
            },
            enabled = node.bool(Prop.ENABLED, true),
        )
    }
}

private fun toggleHaptic(on: Boolean): Int =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        if (on) HapticFeedbackConstants.TOGGLE_ON else HapticFeedbackConstants.TOGGLE_OFF
    } else {
        HapticFeedbackConstants.CONTEXT_CLICK
    }
