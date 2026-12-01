@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.controls

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularWavyProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.WavyProgressIndicatorDefaults
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode
import kotlin.math.floor
import kotlin.math.roundToInt

/**
 * `native_progress`: Material 3 Expressive's wavy linear indicator, its progress eased with the
 * indicator's own spring; indeterminate it travels as the Expressive indeterminate wave. Small
 * and mini sizes are the flat track, as small surfaces call for.
 */
@Composable
internal fun ProgressControl(node: ControlNode, modifier: Modifier) {
    val indeterminate = node.bool(Prop.INDETERMINATE, false)
    val small = node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR) <= ControlSize.SMALL
    val target = node.double(Prop.VALUE, 0.0).toFloat().coerceIn(0f, 1f)
    val progress by animateFloatAsState(target, WavyProgressIndicatorDefaults.ProgressAnimationSpec, label = "progress")
    Box(modifier, contentAlignment = Alignment.Center) {
        val fill = Modifier.fillMaxWidth()
        when {
            indeterminate && small -> LinearProgressIndicator(fill)
            indeterminate -> LinearWavyProgressIndicator(fill)
            small -> LinearProgressIndicator({ progress }, fill)
            else -> LinearWavyProgressIndicator({ progress }, fill)
        }
    }
}

/** Spinner diameters by control size. */
internal fun spinnerSize(size: Int): Dp =
    when (size) {
        ControlSize.MINI -> 24.dp
        ControlSize.SMALL -> 32.dp
        ControlSize.LARGE -> 64.dp
        ControlSize.EXTRA_LARGE -> 96.dp
        else -> 48.dp
    }

/**
 * `native_spinner`: the Expressive `LoadingIndicator`, shapes morphing on the motion scheme;
 * with a fraction, the wavy circular indicator filling.
 */
@Composable
internal fun SpinnerControl(node: ControlNode, modifier: Modifier) {
    val side = spinnerSize(node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR))
    val fraction = (node.props[Prop.VALUE] as? Double)?.toFloat()
    Box(modifier, contentAlignment = Alignment.Center) {
        if (fraction == null || node.bool(Prop.INDETERMINATE, false)) {
            LoadingIndicator(Modifier.size(side))
        } else {
            val progress by animateFloatAsState(
                fraction.coerceIn(0f, 1f),
                WavyProgressIndicatorDefaults.ProgressAnimationSpec,
                label = "spinner",
            )
            CircularWavyProgressIndicator({ progress }, Modifier.size(side))
        }
    }
}

/** Rust's `LevelStyle` ordinals. */
internal object LevelStyle {
    const val RATING = 0
    const val CONTINUOUS = 1
    const val DISCRETE = 2
    const val RELEVANCY = 3
}

/** Level arithmetic, kept pure for tests. */
internal object Levels {
    fun stars(min: Double, max: Double): Int {
        val span = Math.round(max - min).toDouble()
        return if (span.isFinite() && span >= 1) span.toInt().coerceAtMost(10) else 1
    }

    /** `star`, `star_half` or `star-fill` for the star at `index`, by half steps. */
    fun star(value: Double, min: Double, index: Int): String {
        val filled = (value - min) * 2
        val halves = if (filled.isFinite()) filled.roundToInt() else 0
        return when {
            halves >= (index + 1) * 2 -> "star-fill"
            halves == index * 2 + 1 -> "star_half"
            else -> "star"
        }
    }

    /** The meter's colour role: past critical `error`, past warning `tertiary`, else `primary`. */
    fun tone(value: Double, warning: Double?, critical: Double?): Int =
        when {
            critical != null && value >= critical -> 2
            warning != null && value >= warning -> 1
            else -> 0
        }

    /** A discrete meter fills whole segments. */
    fun discrete(value: Double, min: Double, max: Double): Float {
        if (max <= min) return 0f
        val steps = (max - min)
        return (floor(value - min) / steps).toFloat().coerceIn(0f, 1f)
    }
}

/**
 * `native_level`: a rating is a row of Material Symbols stars (tappable when editable, each tap a
 * tick); a capacity or relevancy meter is a flat linear indicator in `primary`, `tertiary` past
 * the warning value and `error` past the critical one.
 */
@Composable
internal fun LevelControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val range = node.doubleRange(Prop.RANGE)
    val min = range?.start ?: 0.0
    val max = range?.endInclusive ?: 5.0
    val value = node.double(Prop.VALUE, min)
    val style = node.int(Prop.LEVEL_STYLE, LevelStyle.RATING)
    val enabled = node.enabled()
    if (style == LevelStyle.RATING) {
        val editable = node.bool(Prop.EDITABLE, false) && enabled
        val view = LocalView.current
        val count = Levels.stars(min, max)
        val color = if (enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
        Row(
            modifier.semantics(mergeDescendants = true) {
                node.label()?.let { contentDescription = it }
                progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), min.toFloat()..max.toFloat(), count - 1)
                if (editable) {
                    setProgress { target ->
                        val next = target.toDouble().coerceIn(min, max)
                        node.props[Prop.VALUE] = next
                        host.sendNumber(node, next)
                        true
                    }
                }
            },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for (index in 0 until count) {
                val tap = if (editable) {
                    Modifier.clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = ripple(bounded = false, radius = 20.dp),
                    ) {
                        val next = min + index + 1
                        node.props[Prop.VALUE] = next
                        Haptics.tick(view)
                        host.sendNumber(node, next)
                    }
                } else {
                    Modifier
                }
                Box(tap.size(32.dp, 48.dp), contentAlignment = Alignment.Center) {
                    SymbolIcon(Levels.star(value, min, index), 24.dp, tint = color)
                }
            }
        }
        return
    }
    val fraction = if (style == LevelStyle.DISCRETE) {
        Levels.discrete(value, min, max)
    } else if (max > min) {
        ((value - min) / (max - min)).toFloat().coerceIn(0f, 1f)
    } else {
        0f
    }
    val scheme = MaterialTheme.colorScheme
    val tone = Levels.tone(value, node.props[Prop.WARNING_VALUE] as? Double, node.props[Prop.CRITICAL_VALUE] as? Double)
    val color = when {
        !enabled -> scheme.onSurface.copy(alpha = 0.38f)
        tone == 2 -> scheme.error
        tone == 1 -> scheme.tertiary
        else -> scheme.primary
    }
    val shown by animateFloatAsState(fraction, MaterialTheme.motionScheme.defaultEffectsSpec(), label = "level")
    Box(modifier.semantics { node.label()?.let { contentDescription = it } }, contentAlignment = Alignment.Center) {
        LinearProgressIndicator(
            progress = { shown },
            modifier = Modifier.fillMaxWidth(),
            color = color,
            trackColor = if (enabled) scheme.secondaryContainer else Color.Transparent,
        )
    }
}
