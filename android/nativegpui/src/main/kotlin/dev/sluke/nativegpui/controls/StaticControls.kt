package dev.sluke.nativegpui.controls

import android.annotation.SuppressLint
import androidx.compose.foundation.Image
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlNode

/** Rust's `LabelAlign` ordinals. */
internal object LabelAlign {
    const val NATURAL = 0
    const val LEFT = 1
    const val CENTER = 2
    const val RIGHT = 3

    fun of(value: Int): TextAlign =
        when (value) {
            LEFT -> TextAlign.Left
            CENTER -> TextAlign.Center
            RIGHT -> TextAlign.Right
            else -> TextAlign.Start
        }
}

/** The text style a label draws and measures with. */
internal fun labelStyle(typography: androidx.compose.material3.Typography, node: ControlNode) =
    labelStyle(typography, node.float(Prop.FONT_SIZE), node.props[Prop.FONT_WEIGHT] as? Int, node.bool(Prop.TABULAR, false))

internal fun labelStyle(
    typography: androidx.compose.material3.Typography,
    fontSize: Float?,
    weight: Int?,
    tabular: Boolean,
) = typography.bodyLarge
    .let { if (fontSize != null && fontSize > 0f) it.copy(fontSize = fontSize.sp, lineHeight = (fontSize * 1.4f).sp) else it }
    .weighted(weight)
    .let { if (tabular) it.copy(fontFeatureSettings = "tnum") else it }

/** `native_label`: a Compose `Text` in the label's role colour, disabled at 38% `onSurface`. */
@Composable
internal fun LabelControl(node: ControlNode, modifier: Modifier) {
    val scheme = MaterialTheme.colorScheme
    val color = if (node.enabled()) {
        node.ink(scheme, isSystemInDarkTheme(), scheme.onSurface)
    } else {
        scheme.onSurface.copy(alpha = 0.38f)
    }
    val wraps = node.bool(Prop.WRAPS, false)
    Box(modifier, contentAlignment = if (wraps) Alignment.TopStart else Alignment.CenterStart) {
        Text(
            node.string(Prop.TITLE).orEmpty(),
            Modifier.fillMaxSize(),
            color = color,
            style = labelStyle(MaterialTheme.typography, node),
            textAlign = LabelAlign.of(node.int(Prop.ALIGN, LabelAlign.NATURAL)),
            maxLines = if (wraps) Int.MAX_VALUE else 1,
            softWrap = wraps,
            overflow = if (node.bool(Prop.TRUNCATES, true)) TextOverflow.Ellipsis else TextOverflow.Clip,
        )
    }
}

/**
 * `native_symbol` and `native_image`: a Material Symbols Rounded glyph by name at the symbol's
 * size in its role colour; a name that is no glyph is the app's drawable of that name. Material
 * Symbols here are drawn at weight 400, so the symbol's weight is not applied.
 */
@Composable
internal fun SymbolControl(node: ControlNode, modifier: Modifier) {
    val symbol = node.string(Prop.SYMBOL)
    val side = (node.float(Prop.FONT_SIZE) ?: 24f).dp
    val untinted = node.bool(Prop.UNTINTED, false)
    val scheme = MaterialTheme.colorScheme
    val tint = node.ink(scheme, isSystemInDarkTheme(), LocalContentColor.current)
    Box(modifier, contentAlignment = Alignment.Center) {
        val vector = symbol?.let(Symbols::vector)
        if (vector != null) {
            Icon(vector, contentDescription = null, modifier = Modifier.size(side), tint = tint)
            return@Box
        }
        val resource = drawable(node.string(Prop.TITLE))
        if (resource != 0) {
            Image(
                painterResource(resource),
                contentDescription = null,
                modifier = Modifier.fillMaxSize(),
                colorFilter = if (untinted) null else ColorFilter.tint(tint),
            )
        }
    }
}

/** The app's drawable named `name`; image names are only known at run time. */
@SuppressLint("DiscouragedApi")
@Composable
private fun drawable(name: String?): Int {
    val context = LocalContext.current
    val resources = LocalResources.current
    return remember(name, resources) {
        if (name.isNullOrEmpty() || !Regex("[a-z0-9_]{1,128}").matches(name)) {
            0
        } else {
            resources.getIdentifier(name, "drawable", context.packageName)
        }
    }
}

/** `native_rule`: Material's divider along the longer side, in `outlineVariant` by default. */
@Composable
internal fun RuleControl(node: ControlNode, modifier: Modifier) {
    val scheme = MaterialTheme.colorScheme
    val color = node.ink(scheme, isSystemInDarkTheme(), scheme.outlineVariant)
    val radius = (node.float(Prop.CORNER_RADIUS) ?: 0f).dp
    val shaped = modifier.clip(RoundedCornerShape(radius))
    if (node.width >= node.height) {
        HorizontalDivider(shaped, thickness = node.height.dp, color = color)
    } else {
        VerticalDivider(shaped, thickness = node.width.dp, color = color)
    }
}
