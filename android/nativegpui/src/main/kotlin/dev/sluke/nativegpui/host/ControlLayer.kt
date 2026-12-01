package dev.sluke.nativegpui.host

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.AbstractComposeView
import androidx.compose.ui.unit.Constraints
import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.controls.SwitchControl
import dev.sluke.nativegpui.feedback.AlertControl
import dev.sluke.nativegpui.feedback.FormListControl
import dev.sluke.nativegpui.feedback.SnackbarControl
import dev.sluke.nativegpui.feedback.TopBarControl
import dev.sluke.nativegpui.theme.NativeGpuiTheme
import kotlin.math.roundToInt

/**
 * The one composition that draws every hosted Material control over GPUI's surface. It also runs
 * GPUI's frames ([FrameDriver]) inside Compose's frame clock, so each frame's batch is applied
 * before this frame's layout. Where no control is hit, a touch is not consumed and falls through
 * to the surface view below.
 */
@SuppressLint("ViewConstructor")
class ControlLayer(
    context: Context,
    private val host: ControlHost,
    private val driver: FrameDriver,
) : AbstractComposeView(context) {
    /** Whether the current touch stream's down landed on a hosted control. */
    var tookDown = false
        private set

    init {
        isFocusable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val handled = super.dispatchTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_DOWN) tookDown = handled
        return handled
    }

    @Composable
    override fun Content() {
        LaunchedEffect(driver) {
            while (true) {
                driver.awaitRequest()
                withFrameNanos { frameNanos -> driver.frame(frameNanos)?.let(host::apply) }
            }
        }
        NativeGpuiTheme {
            Box(Modifier.fillMaxSize()) { Nodes(host.roots, host) }
        }
    }
}

@Composable
private fun Nodes(nodes: List<ControlNode>, host: ControlHost) {
    for (node in nodes) {
        key(node.id) { NodeContent(node, host) }
    }
}

@Composable
internal fun NodeContent(node: ControlNode, host: ControlHost) {
    if (node.hidden) return
    val modifier = Modifier
        .frame(node)
        .graphicsLayer { alpha = node.alpha }
    when (node.kind) {
        Kind.CLIP -> Box(modifier.clipToBounds()) { Nodes(node.children, host) }
        Kind.SWITCH -> SwitchControl(node, host, modifier)
        Kind.ALERT -> AlertControl(node, host)
        Kind.SNACKBAR -> SnackbarControl(node, host, modifier)
        Kind.FORM -> FormListControl(node, host, modifier)
        Kind.TOP_APP_BAR -> TopBarControl(node, host, modifier)
        else -> Unit
    }
}

/**
 * Takes the parent's whole area and puts the content at the node's frame: size read while
 * measuring, position and z only while placing, so a node that only moved is placed again
 * without remeasuring or recomposing.
 */
private fun Modifier.frame(node: ControlNode): Modifier = layout { measurable, constraints ->
    val width = (node.width * density).roundToInt().coerceAtLeast(0)
    val height = (node.height * density).roundToInt().coerceAtLeast(0)
    val placeable = measurable.measure(Constraints.fixed(width, height))
    val outerWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else width
    val outerHeight = if (constraints.hasBoundedHeight) constraints.maxHeight else height
    layout(outerWidth, outerHeight) {
        placeable.place((node.x * density).roundToInt(), (node.y * density).roundToInt(), node.z)
    }
}
