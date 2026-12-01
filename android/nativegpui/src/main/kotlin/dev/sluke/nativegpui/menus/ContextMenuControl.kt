package dev.sluke.nativegpui.menus

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** Event channels on a context menu node, as `context_menu.rs` numbers them. */
private const val PICK = 0
private const val CLOSE = 1

/**
 * `native_context_menu`: GPUI recognizes the long press over its region and bumps the node's
 * open serial with the touch point; the menu opens there, with the long-press haptic. The node
 * itself takes no touches, so the region's content stays GPUI's.
 */
@Composable
internal fun ContextMenuControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val serial = (node.props[Prop.OPEN_SERIAL] as? Long) ?: 0L
    var shown by remember { mutableLongStateOf(serial) }
    var open by remember { mutableLongStateOf(0L) }
    val view = LocalView.current
    LaunchedEffect(serial) {
        if (serial != shown) {
            shown = serial
            open = serial
            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        }
    }
    @Suppress("UNCHECKED_CAST")
    val entries = node.props[Prop.MENU] as? List<BatchMenuEntry> ?: emptyList()
    @Suppress("UNCHECKED_CAST")
    val anchor = node.props[Prop.ANCHOR] as? ClosedFloatingPointRange<Double>
    Box(modifier) {
        // A point-sized anchor where the finger was; the menu opens below it.
        Box(
            Modifier
                .offset((anchor?.start ?: 0.0).toFloat().dp, (anchor?.endInclusive ?: 0.0).toFloat().dp)
                .size(0.dp),
        ) {
            NativeMenu(
                entries = entries,
                expanded = open != 0L && entries.isNotEmpty(),
                onDismiss = {
                    open = 0L
                    host.sendMenuClose(node, CLOSE)
                },
                onPick = { index ->
                    open = 0L
                    host.sendMenuPick(node, index, PICK)
                },
            )
        }
    }
}
