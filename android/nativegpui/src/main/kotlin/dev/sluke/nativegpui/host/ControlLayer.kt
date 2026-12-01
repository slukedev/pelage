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
import dev.sluke.nativegpui.controls.ButtonControl
import dev.sluke.nativegpui.controls.CheckboxControl
import dev.sluke.nativegpui.controls.ColorWellControl
import dev.sluke.nativegpui.controls.DatePickerControl
import dev.sluke.nativegpui.controls.LabelControl
import dev.sluke.nativegpui.controls.LevelControl
import dev.sluke.nativegpui.controls.PathControl
import dev.sluke.nativegpui.controls.PopupControl
import dev.sluke.nativegpui.controls.ProgressControl
import dev.sluke.nativegpui.controls.RadioControl
import dev.sluke.nativegpui.controls.RuleControl
import dev.sluke.nativegpui.controls.SegmentedControl
import dev.sluke.nativegpui.controls.SliderControl
import dev.sluke.nativegpui.controls.SpinnerControl
import dev.sluke.nativegpui.controls.StepperControl
import dev.sluke.nativegpui.controls.SwitchControl
import dev.sluke.nativegpui.feedback.AlertControl
import dev.sluke.nativegpui.feedback.FormListControl
import dev.sluke.nativegpui.feedback.SnackbarControl
import dev.sluke.nativegpui.feedback.TopBarControl
import dev.sluke.nativegpui.controls.SymbolControl
import dev.sluke.nativegpui.controls.TextFieldControl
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
        Kind.BUTTON -> ButtonControl(node, host, modifier)
        Kind.CHECKBOX -> CheckboxControl(node, host, modifier)
        Kind.RADIO -> RadioControl(node, host, modifier)
        Kind.SEGMENTED -> SegmentedControl(node, host, modifier)
        Kind.SLIDER -> SliderControl(node, host, modifier)
        Kind.STEPPER -> StepperControl(node, host, modifier)
        Kind.PROGRESS -> ProgressControl(node, modifier)
        Kind.SPINNER -> SpinnerControl(node, modifier)
        Kind.LEVEL -> LevelControl(node, host, modifier)
        Kind.TEXT_FIELD, Kind.SECURE_FIELD, Kind.SEARCH_FIELD, Kind.COMBO_BOX -> TextFieldControl(node, host, modifier)
        Kind.POPUP -> PopupControl(node, host, modifier)
        Kind.PATH_CONTROL -> PathControl(node, host, modifier)
        Kind.DATE_PICKER -> DatePickerControl(node, host, modifier)
        Kind.COLOR_WELL -> ColorWellControl(node, host, modifier)
        Kind.LABEL -> LabelControl(node, modifier)
        Kind.SYMBOL -> SymbolControl(node, modifier)
        Kind.RULE -> RuleControl(node, modifier)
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
