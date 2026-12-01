@file:OptIn(ExperimentalMaterial3Api::class)

package dev.sluke.nativegpui.controls

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** Rust's `ColorWellStyle` ordinals. */
internal object WellStyle {
    const val SWATCH = 0
    const val MINIMAL = 1
    const val EXPANDED = 2
}

/** Colour arithmetic, kept pure for tests: HSV in 0..360, 0..1, 0..1, alpha 0..1. */
internal object Hsv {
    fun toArgb(hue: Float, saturation: Float, value: Float, alpha: Float): Int {
        val h = ((hue % 360f) + 360f) % 360f / 60f
        val c = value * saturation
        val x = c * (1 - kotlin.math.abs(h % 2 - 1))
        val m = value - c
        val (r, g, b) = when (h.toInt()) {
            0 -> Triple(c, x, 0f)
            1 -> Triple(x, c, 0f)
            2 -> Triple(0f, c, x)
            3 -> Triple(0f, x, c)
            4 -> Triple(x, 0f, c)
            else -> Triple(c, 0f, x)
        }
        fun channel(v: Float) = ((v + m) * 255f + 0.5f).toInt().coerceIn(0, 255)
        val a = (alpha * 255f + 0.5f).toInt().coerceIn(0, 255)
        return (a shl 24) or (channel(r) shl 16) or (channel(g) shl 8) or channel(b)
    }

    fun fromArgb(argb: Int): FloatArray {
        val r = (argb shr 16 and 0xff) / 255f
        val g = (argb shr 8 and 0xff) / 255f
        val b = (argb and 0xff) / 255f
        val max = maxOf(r, g, b)
        val min = minOf(r, g, b)
        val d = max - min
        val hue = when {
            d == 0f -> 0f
            max == r -> 60f * (((g - b) / d) % 6f)
            max == g -> 60f * ((b - r) / d + 2f)
            else -> 60f * ((r - g) / d + 4f)
        }.let { if (it < 0) it + 360f else it }
        val saturation = if (max == 0f) 0f else d / max
        return floatArrayOf(hue, saturation, max, (argb ushr 24) / 255f)
    }
}

/** Material's palette: twelve hues at three tones, and greys. */
private val PALETTE: List<List<Int>> = listOf(
    listOf(0xFFB3261E, 0xFFC2185B, 0xFF7B1FA2, 0xFF512DA8, 0xFF303F9F, 0xFF1976D2, 0xFF0288D1, 0xFF00838F, 0xFF00796B, 0xFF388E3C, 0xFFF57C00, 0xFF5D4037),
    listOf(0xFFE57373, 0xFFF06292, 0xFFBA68C8, 0xFF9575CD, 0xFF7986CB, 0xFF64B5F6, 0xFF4FC3F7, 0xFF4DD0E1, 0xFF4DB6AC, 0xFF81C784, 0xFFFFB74D, 0xFFA1887F),
    listOf(0xFFFFCDD2, 0xFFF8BBD0, 0xFFE1BEE7, 0xFFD1C4E9, 0xFFC5CAE9, 0xFFBBDEFB, 0xFFB3E5FC, 0xFFB2EBF2, 0xFFB2DFDB, 0xFFC8E6C9, 0xFFFFE0B2, 0xFFD7CCC8),
    listOf(0xFF000000, 0xFF212121, 0xFF424242, 0xFF616161, 0xFF757575, 0xFF9E9E9E, 0xFFBDBDBD, 0xFFE0E0E0, 0xFFEEEEEE, 0xFFF5F5F5, 0xFFFAFAFA, 0xFFFFFFFF),
).map { row -> row.map { it.toInt() } }

/**
 * `native_color_well`: a swatch (a circle, smaller when minimal, a wide pill when expanded) that
 * opens a Material bottom sheet to pick from: a palette grid and hue, saturation and brightness
 * sliders, alpha too when supported. Every change is reported as it happens, as the macOS panel
 * does. Android has no system colour picker.
 */
@Composable
internal fun ColorWellControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val argb = node.int(Prop.COLOR, 0xFF000000.toInt())
    val style = node.int(Prop.STYLE, WellStyle.SWATCH)
    val enabled = node.enabled()
    var open by remember { mutableStateOf(false) }
    val (size, shape) = when (style) {
        WellStyle.MINIMAL -> Pair(Modifier.size(24.dp), CircleShape)
        WellStyle.EXPANDED -> Pair(Modifier.size(width = 64.dp, height = 36.dp), RoundedCornerShape(18.dp))
        else -> Pair(Modifier.size(36.dp), CircleShape)
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        Swatch(
            Color(argb),
            shape,
            size
                .semantics {
                    role = Role.Button
                    node.label()?.let { contentDescription = it }
                }
                .clickable(enabled = enabled) { open = true },
        )
    }
    if (open) {
        ColorSheet(argb, node.bool(Prop.SUPPORTS_ALPHA, true), { open = false }) { picked ->
            node.props[Prop.COLOR] = picked
            host.sendColor(node, picked)
        }
    }
}

@Composable
private fun Swatch(color: Color, shape: Shape, modifier: Modifier) {
    Box(
        modifier
            .clip(shape)
            .background(color, shape)
            .border(1.dp, MaterialTheme.colorScheme.outline, shape),
    )
}

@Composable
private fun ColorSheet(initial: Int, alpha: Boolean, dismiss: () -> Unit, pick: (Int) -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var hsv by remember { mutableStateOf(Hsv.fromArgb(initial)) }
    val view = LocalView.current
    val set = { next: FloatArray ->
        hsv = next
        pick(Hsv.toArgb(next[0], next[1], next[2], if (alpha) next[3] else 1f))
    }
    ModalBottomSheet(onDismissRequest = dismiss, sheetState = sheet) {
        Column(
            Modifier.padding(horizontal = 24.dp).padding(bottom = 16.dp).navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            for (row in PALETTE) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    for (color in row) {
                        val chosen = Hsv.toArgb(hsv[0], hsv[1], hsv[2], 1f) == (color or 0xFF000000.toInt())
                        Swatch(
                            Color(color),
                            CircleShape,
                            Modifier
                                .size(if (chosen) 28.dp else 24.dp)
                                .semantics { selected = chosen }
                                .clickable {
                                    Haptics.tick(view)
                                    set(Hsv.fromArgb(color).also { it[3] = hsv[3] })
                                },
                        )
                    }
                }
            }
            Channel("Hue", hsv[0], 0f..360f) { set(hsv.copyOf().also { c -> c[0] = it }) }
            Channel("Saturation", hsv[1], 0f..1f) { set(hsv.copyOf().also { c -> c[1] = it }) }
            Channel("Brightness", hsv[2], 0f..1f) { set(hsv.copyOf().also { c -> c[2] = it }) }
            if (alpha) Channel("Opacity", hsv[3], 0f..1f) { set(hsv.copyOf().also { c -> c[3] = it }) }
            Swatch(
                Color(Hsv.toArgb(hsv[0], hsv[1], hsv[2], if (alpha) hsv[3] else 1f)),
                RoundedCornerShape(16.dp),
                Modifier.fillMaxWidth().size(height = 48.dp, width = 0.dp),
            )
        }
    }
}

@Composable
private fun Channel(name: String, value: Float, range: ClosedFloatingPointRange<Float>, change: (Float) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(name, style = MaterialTheme.typography.labelLarge, modifier = Modifier.width(96.dp))
        Slider(value, change, Modifier.weight(1f), valueRange = range)
    }
}
