@file:OptIn(ExperimentalMaterial3Api::class)

package dev.sluke.nativegpui.controls

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.VerticalSlider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode
import kotlin.math.roundToInt

/** Slider arithmetic, kept pure for tests. */
internal object Stops {
    /** Material's `steps` are the stops between the ends: `ticks - 2` when snapping. */
    fun steps(ticks: Int, snap: Boolean): Int = if (snap && ticks >= 2) ticks - 2 else 0

    /** The stop `value` sits on, or -1 for a continuous slider. */
    fun index(value: Float, start: Float, end: Float, steps: Int): Int {
        if (steps <= 0 || end <= start) return -1
        return ((value - start) / (end - start) * (steps + 1)).roundToInt()
    }
}

/**
 * `native_slider`: Material 3 Expressive's slider, the thin handle with a gap in the track and
 * stop indicators when it snaps. Each new stop plays a detent haptic. While the user drags, the
 * app's echo of the value is not applied back, so the handle never fights the finger; horizontal
 * drags stay the slider's inside GPUI scroll areas ([ControlHost.ownDragAxesAt]).
 */
@Composable
internal fun SliderControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val range = node.doubleRange(Prop.RANGE)
    val start = range?.start?.toFloat() ?: 0f
    val end = (range?.endInclusive?.toFloat() ?: 1f).let { if (it > start) it else start + 1f }
    val steps = Stops.steps(node.int(Prop.TICKS, 0), node.bool(Prop.SNAP_TO_TICKS, false))
    val value = node.double(Prop.VALUE, start.toDouble()).toFloat().coerceIn(start, end)
    val vertical = node.bool(Prop.VERTICAL, false)
    val view = LocalView.current
    val interaction = remember { MutableInteractionSource() }
    val dragged by interaction.collectIsDraggedAsState()
    val pressed by interaction.collectIsPressedAsState()
    val state = remember(node, steps, start, end) { SliderState(value, steps, start..end) }
    val change = { next: Float ->
        if (Stops.index(next, start, end, steps) != Stops.index(state.value, start, end, steps)) {
            Haptics.detent(view)
        }
        state.value = next
        node.props[Prop.VALUE] = next.toDouble()
        host.sendNumber(node, next.toDouble())
    }
    SideEffect {
        if (!dragged && !pressed && state.value != value) state.value = value
    }
    Box(modifier.described(node.label()), contentAlignment = Alignment.Center) {
        if (vertical) {
            VerticalSlider(
                state = state,
                onValueChange = change,
                modifier = Modifier.fillMaxHeight(),
                enabled = node.enabled(),
                interactionSource = interaction,
            )
        } else {
            Slider(
                state = state,
                onValueChange = change,
                modifier = Modifier.fillMaxWidth(),
                enabled = node.enabled(),
                interactionSource = interaction,
            )
        }
    }
}
