package dev.sluke.nativegpui.host

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.accessibility.AccessibilityManager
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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.platform.AbstractComposeView
import androidx.compose.ui.unit.Constraints
import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.controls.SwitchControl
import dev.sluke.nativegpui.dialogs.DialogRequests
import dev.sluke.nativegpui.menus.ContextMenuControl
import dev.sluke.nativegpui.navigation.NavigationPageBar
import dev.sluke.nativegpui.theme.NativeGpuiTheme
import kotlin.math.roundToInt

/** How long GPUI's tree stays mirrored after the last accessibility service went away. */
private const val MIRROR_LINGER_MS = 15_000L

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

    private val accessibility = context.getSystemService(AccessibilityManager::class.java)
    private val quiet = Handler(Looper.getMainLooper())
    private val stopMirror = Runnable { host.setA11yActive(false) }

    /**
     * GPUI's tree is mirrored while any accessibility service is on. Turning off waits a while,
     * so a service that reconnects (uiautomator does, per dump) finds the mirror still there.
     */
    private val listener = AccessibilityManager.AccessibilityStateChangeListener { on -> follow(on) }

    init {
        isFocusable = false
    }

    private fun follow(on: Boolean) {
        quiet.removeCallbacks(stopMirror)
        if (on) host.setA11yActive(true) else quiet.postDelayed(stopMirror, MIRROR_LINGER_MS)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        accessibility?.addAccessibilityStateChangeListener(listener)
        follow(accessibility?.isEnabled == true)
    }

    override fun onDetachedFromWindow() {
        accessibility?.removeAccessibilityStateChangeListener(listener)
        quiet.removeCallbacks(stopMirror)
        super.onDetachedFromWindow()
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
            Box(Modifier.fillMaxSize()) {
                A11yMirror(host)
                Nodes(host.roots, host)
                NavigationPageBar(host)
                DialogRequests(host)
            }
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
private fun NodeContent(node: ControlNode, host: ControlHost) {
    if (node.hidden) return
    val order = host.mirrorOrder[node.id]
    val modifier = Modifier
        .frame(node)
        .graphicsLayer { alpha = node.alpha }
        .then(if (order != null) Modifier.semantics { traversalIndex = order.toFloat() } else Modifier)
    when (node.kind) {
        Kind.CLIP -> Box(modifier.clipToBounds()) { Nodes(node.children, host) }
        Kind.SWITCH -> SwitchControl(node, host, modifier)
        Kind.CONTEXT_MENU -> ContextMenuControl(node, host, modifier)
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
