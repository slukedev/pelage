package dev.sluke.pelage.host

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.chrome.PageChromeLayer
import dev.sluke.pelage.chrome.PageSearchView
import dev.sluke.pelage.chrome.ProvidePageSearch
import dev.sluke.pelage.chrome.SheetScrim
import dev.sluke.pelage.chrome.TabNavigation
import dev.sluke.pelage.DebugLog
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.controls.BannerControl
import dev.sluke.pelage.controls.ButtonControl
import dev.sluke.pelage.controls.CheckboxControl
import dev.sluke.pelage.controls.ColorWellControl
import dev.sluke.pelage.controls.DatePickerControl
import dev.sluke.pelage.controls.LabelControl
import dev.sluke.pelage.controls.LevelControl
import dev.sluke.pelage.controls.LinkControl
import dev.sluke.pelage.controls.PathControl
import dev.sluke.pelage.controls.PopupControl
import dev.sluke.pelage.controls.ProgressControl
import dev.sluke.pelage.controls.RadioControl
import dev.sluke.pelage.controls.RuleControl
import dev.sluke.pelage.controls.SegmentedControl
import dev.sluke.pelage.controls.SliderControl
import dev.sluke.pelage.controls.SpinnerControl
import dev.sluke.pelage.controls.SplitButtonControl
import dev.sluke.pelage.controls.StatusPageControl
import dev.sluke.pelage.controls.StepperControl
import dev.sluke.pelage.controls.SwitchControl
import dev.sluke.pelage.dialogs.DialogRequests
import dev.sluke.pelage.menus.ContextMenuControl
import dev.sluke.pelage.navigation.NavigationPageBar
import dev.sluke.pelage.feedback.AlertControl
import dev.sluke.pelage.feedback.FormListControl
import dev.sluke.pelage.feedback.SnackbarControl
import dev.sluke.pelage.feedback.TopBarControl
import dev.sluke.pelage.controls.SymbolControl
import dev.sluke.pelage.controls.TabsControl
import dev.sluke.pelage.controls.TextFieldControl
import dev.sluke.pelage.controls.TextViewControl
import dev.sluke.pelage.theme.PelageTheme
import kotlin.math.roundToInt

/** How long GPUI's tree stays mirrored after the last accessibility service went away. */
private const val MIRROR_LINGER_MS = 15_000L

/** A frame clock callback this long is logged, so a stall names its side. */
private const val SLOW_FRAME_MS = 100L
private const val TAG = "pelage"

/** From here search docks beside the title instead of opening full screen. */
private val WIDE_CHROME = 600.dp

private val LEAVES_WHEN_HIDDEN = setOf(Kind.ALERT, Kind.PROGRESS, Kind.SPINNER)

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
        // The controls' own semantics and GPUI's mirrored nodes are one tree here, in reading order.
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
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
                withFrameNanos { frameNanos ->
                    val started = SystemClock.uptimeMillis()
                    val batch = DebugLog.trace("ng:gpui") { driver.frame(frameNanos) }
                    val drawn = SystemClock.uptimeMillis()
                    batch?.let(host::apply)
                    val applied = SystemClock.uptimeMillis()
                    if (applied - started >= SLOW_FRAME_MS) {
                        DebugLog.d(TAG) {
                            val split = if (batch == null) {
                                ""
                            } else {
                                " (decode ${host.decodeNanos / 1_000_000} ms, writes " +
                                    "${host.writeNanos / 1_000_000} ms, ${host.ops} ops)"
                            }
                            "frame clock: GPUI ${drawn - started} ms, control batch ${applied - drawn} ms$split"
                        }
                    }
                }
            }
        }
        PelageTheme {
            ProvidePageSearch {
                BoxWithConstraints(Modifier.fillMaxSize()) {
                    A11yMirror(host)
                    Nodes(host.roots, host)
                    NavigationPageBar(host)
                    TabNavigation(host)
                    PageChromeLayer(host)
                    PageSearchView(host, wide = maxWidth >= WIDE_CHROME)
                    SheetScrim(host)
                    DialogRequests(host)
                }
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
internal fun NodeContent(node: ControlNode, host: ControlHost, atOrigin: Boolean = false) {
    // A hidden node stays composed, so scrolling does not rebuild it on the UI thread and a
    // focused field keeps focus and its input connection; [frame] neither measures nor places
    // it, which also keeps it out of drawing, touch, semantics and focus search. These kinds
    // leave instead: an alert shows as a dialog whatever its frame, and indicators animate
    // for as long as they are composed.
    if (node.kind in LEAVES_WHEN_HIDDEN && node.hidden) return
    val order = host.mirrorOrder[node.id]
    val modifier = Modifier
        .frame(node, atOrigin)
        .graphicsLayer { alpha = node.alpha }
        .then(if (order != null) Modifier.semantics { traversalIndex = order.toFloat() } else Modifier)
    when (node.kind) {
        Kind.CLIP -> Box(modifier.clipToBounds()) { Nodes(node.children, host) }
        Kind.SWITCH -> SwitchControl(node, host, modifier)
        Kind.CONTEXT_MENU -> ContextMenuControl(node, host, modifier)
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
        Kind.TEXT_VIEW -> TextViewControl(node, host, modifier)
        Kind.TABS -> TabsControl(node, host, modifier)
        Kind.LINK -> LinkControl(node, host, modifier)
        Kind.POPUP -> PopupControl(node, host, modifier)
        Kind.PATH_CONTROL -> PathControl(node, host, modifier)
        Kind.DATE_PICKER -> DatePickerControl(node, host, modifier)
        Kind.COLOR_WELL -> ColorWellControl(node, host, modifier)
        Kind.LABEL -> LabelControl(node, modifier)
        Kind.SYMBOL -> SymbolControl(node, modifier)
        Kind.RULE -> RuleControl(node, modifier)
        Kind.BANNER -> BannerControl(node, host, modifier)
        Kind.STATUS_PAGE -> StatusPageControl(node, host, modifier)
        Kind.SPLIT_BUTTON -> SplitButtonControl(node, host, modifier)
        else -> Unit
    }
}

/**
 * Takes the parent's whole area and puts the content at the node's frame: size read while
 * measuring, position and z only while placing, so a node that only moved is placed again
 * without remeasuring or recomposing. [atOrigin] keeps the size and drops the position, for a
 * parent that places the node itself.
 */
private fun Modifier.frame(node: ControlNode, atOrigin: Boolean = false): Modifier = layout { measurable, constraints ->
    if (node.hidden) {
        return@layout layout(
            if (constraints.hasBoundedWidth) constraints.maxWidth else 0,
            if (constraints.hasBoundedHeight) constraints.maxHeight else 0,
        ) {}
    }
    val width = (node.width * density).roundToInt().coerceAtLeast(0)
    val height = (node.height * density).roundToInt().coerceAtLeast(0)
    val placeable = measurable.measure(Constraints.fixed(width, height))
    val outerWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else width
    val outerHeight = if (constraints.hasBoundedHeight) constraints.maxHeight else height
    layout(outerWidth, outerHeight) {
        if (atOrigin) {
            placeable.place(0, 0, node.z)
        } else {
            placeable.place((node.x * density).roundToInt(), (node.y * density).roundToInt(), node.z)
        }
    }
}
