@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.controls

import android.view.ViewConfiguration
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButtonShapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode
import kotlinx.coroutines.delay

/** Stepper arithmetic, kept pure for tests. */
internal object Stepping {
    /** The value after one step `up` or down, clamped or wrapped to the range. */
    fun next(value: Double, increment: Double, min: Double, max: Double, wraps: Boolean, up: Boolean): Double {
        val step = if (increment.isFinite() && increment > 0) increment else 1.0
        if (min >= max) return min
        val next = if (up) value + step else value - step
        return when {
            next > max -> if (wraps) min else max
            next < min -> if (wraps) max else min
            else -> next
        }
    }
}

/**
 * `native_stepper`: Android has no stepper, so a compact connected pair of tonal icon buttons,
 * remove and add, as Material's connected button group draws them. Holding one repeats after
 * the long-press timeout at the key-repeat rate, with a detent haptic per step; an end that
 * cannot step further is disabled unless the stepper wraps.
 */
@Composable
internal fun StepperControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val range = node.doubleRange(Prop.RANGE)
    val min = range?.start ?: -Double.MAX_VALUE
    val max = range?.endInclusive ?: Double.MAX_VALUE
    val value = node.double(Prop.VALUE, 0.0)
    val increment = node.double(Prop.INCREMENT, 1.0)
    val wraps = node.bool(Prop.WRAPS, false)
    val repeats = node.bool(Prop.AUTOREPEAT, true)
    val enabled = node.enabled()
    val view = LocalView.current
    val step = { up: Boolean ->
        val current = node.double(Prop.VALUE, 0.0)
        val next = Stepping.next(current, increment, min, max, wraps, up)
        if (next != current) {
            node.props[Prop.VALUE] = next
            Haptics.detent(view)
            host.sendNumber(node, next)
        }
    }
    val label = node.label()
    Row(
        modifier.semantics(mergeDescendants = true) {
            if (label != null) contentDescription = label
            progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), min.toFloat()..max.toFloat())
            setProgress { target ->
                val next = target.toDouble().coerceIn(min, max)
                node.props[Prop.VALUE] = next
                host.sendNumber(node, next)
                true
            }
        },
        horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val leading = ButtonGroupDefaults.connectedLeadingButtonShapes()
        val trailing = ButtonGroupDefaults.connectedTrailingButtonShapes()
        StepButton(
            "remove", IconButtonShapes(leading.shape, leading.pressedShape),
            enabled && (wraps || value > min), repeats,
        ) { step(false) }
        StepButton(
            "add", IconButtonShapes(trailing.shape, trailing.pressedShape),
            enabled && (wraps || value < max), repeats,
        ) { step(true) }
    }
}

@Composable
private fun StepButton(
    symbol: String,
    shapes: IconButtonShapes,
    enabled: Boolean,
    repeats: Boolean,
    step: () -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val latest by rememberUpdatedState(step)
    val repeated = remember { booleanArrayOf(false) }
    LaunchedEffect(pressed, repeats, enabled) {
        if (!pressed || !repeats || !enabled) return@LaunchedEffect
        repeated[0] = false
        delay(ViewConfiguration.getLongPressTimeout().toLong())
        while (true) {
            repeated[0] = true
            latest()
            delay(ViewConfiguration.getKeyRepeatDelay().toLong())
        }
    }
    FilledTonalIconButton(
        onClick = {
            // A hold already stepped; its release is not one more step.
            if (!repeated[0]) step()
            repeated[0] = false
        },
        shapes = shapes,
        modifier = Modifier.size(width = 48.dp, height = 40.dp),
        enabled = enabled,
        interactionSource = interaction,
    ) {
        SymbolIcon(symbol, 24.dp)
    }
}
