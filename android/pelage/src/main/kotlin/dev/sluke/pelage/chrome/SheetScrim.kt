package dev.sluke.pelage.chrome

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import kotlin.coroutines.cancellation.CancellationException

/** Material's scrim behind a modal bottom sheet. */
private const val SCRIM_ALPHA = 0.32f

/** The sheet's top corners, as GPUI draws them. */
private const val RADIUS_DP = 28f

/** Whether a modal sheet is up, so the chrome under it takes no taps. */
internal fun sheetCovers(host: ControlHost): Boolean = host.sheet?.bool(Prop.SHOWN, false) == true

/** The sheet's hole in window pixels: where GPUI draws the sheet, with its rounded top. */
private fun hole(node: ControlNode, density: Density, height: Float): Path {
    @Suppress("UNCHECKED_CAST")
    val cutout = node.props[Prop.CUTOUT] as? ClosedFloatingPointRange<Double>
    val top = node.double(Prop.CUTOUT_TOP, 0.0).toFloat() * density.density
    val start = (cutout?.start?.toFloat() ?: 0f) * density.density
    val end = (cutout?.endInclusive?.toFloat() ?: 0f) * density.density
    val radius = CornerRadius(RADIUS_DP * density.density)
    return Path().apply {
        addRoundRect(RoundRect(Rect(start, top, end, height), radius, radius, CornerRadius.Zero, CornerRadius.Zero))
    }
}

/** Draws this chrome everywhere but the sheet's hole, so the sheet GPUI draws shows over it. */
internal fun Modifier.outsideSheet(host: ControlHost): Modifier = drawWithContent {
    val node = host.sheet
    if (node == null || !node.bool(Prop.SHOWN, false)) {
        drawContent()
    } else {
        clipPath(hole(node, this, size.height), ClipOp.Difference) { this@drawWithContent.drawContent() }
    }
}

/**
 * A modal bottom sheet's scrim over the page and its chrome, leaving a hole where GPUI draws the
 * sheet, so neither dims it. A tap on the scrim dismisses the sheet; Back and the predictive back
 * gesture pop a page pushed inside it, else dismiss it, their progress previewing either. Touches in the hole fall through
 * to GPUI.
 */
@Composable
internal fun SheetScrim(host: ControlHost) {
    val node = host.sheet ?: return
    if (!node.bool(Prop.SHOWN, false)) return
    val fraction = node.double(Prop.VALUE, 0.0).toFloat().coerceIn(0f, 1f)
    val scrim = MaterialTheme.colorScheme.scrim
    PredictiveBackHandler(enabled = true) { progress ->
        try {
            progress.collect { host.sendNumber(node, it.progress.toDouble(), SheetChannel.BACK) }
            host.sendCancel(node, SheetChannel.BACK_DONE)
        } catch (cancelled: CancellationException) {
            host.sendNumber(node, 0.0, SheetChannel.BACK)
            throw cancelled
        }
    }
    Canvas(Modifier.fillMaxSize()) {
        clipPath(hole(node, this, size.height), ClipOp.Difference) {
            drawRect(scrim.copy(alpha = SCRIM_ALPHA * fraction), Offset.Zero, size)
        }
    }
    // Taps land on three bands around the hole, so a touch in the hole reaches GPUI's sheet.
    @Suppress("UNCHECKED_CAST")
    val cutout = node.props[Prop.CUTOUT] as? ClosedFloatingPointRange<Double>
    val top = node.double(Prop.CUTOUT_TOP, 0.0).toFloat().dp
    val start = (cutout?.start?.toFloat() ?: 0f).dp
    val end = (cutout?.endInclusive?.toFloat() ?: 0f).dp
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val dismiss = Modifier.pointerInput(node) {
            detectTapGestures { host.sendCancel(node, SheetChannel.DISMISS) }
        }
        Box(
            dismiss.size(maxWidth, top).semantics {
                contentDescription = "Dismiss"
                onClick {
                    host.sendCancel(node, SheetChannel.DISMISS)
                    true
                }
            },
        )
        Box(dismiss.offset(0.dp, top).size(start, maxHeight - top))
        Box(dismiss.offset(end, top).size((maxWidth - end).coerceAtLeast(0.dp), maxHeight - top))
    }
}
