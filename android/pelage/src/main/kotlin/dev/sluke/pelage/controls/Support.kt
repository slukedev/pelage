package dev.sluke.pelage.controls

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.Icon
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlNode

/** Rust's `ButtonKind` (`controls/rules.rs`). */
internal object ButtonKind {
    const val FILLED = 0
    const val TONAL = 1
    const val OUTLINED = 2
    const val TEXT = 3
    const val ICON = 4
    const val FILLED_ICON = 5
    const val TONAL_ICON = 6
    const val OUTLINED_ICON = 7
    const val CHIP = 8
    const val DISCLOSURE = 9
    const val PUSH_DISCLOSURE = 10
    const val HELP = 11

    fun isIcon(kind: Int): Boolean = kind in ICON..OUTLINED_ICON || kind == DISCLOSURE || kind == HELP
}

/** Rust's `ControlSize` ordinals. */
internal object ControlSize {
    const val MINI = 0
    const val SMALL = 1
    const val REGULAR = 2
    const val LARGE = 3
    const val EXTRA_LARGE = 4
}

/** Material 3 Expressive's button sizes, by control size: XS 32, S 40, M 56, L 96, XL 136 dp. */
internal fun buttonHeight(size: Int): Dp =
    when (size) {
        ControlSize.MINI, ControlSize.SMALL -> 32.dp
        ControlSize.LARGE -> 56.dp
        ControlSize.EXTRA_LARGE -> 96.dp
        else -> 40.dp
    }

/** The label style Material gives each button size. */
internal fun buttonTextStyle(typography: Typography, size: Int): TextStyle =
    when (size) {
        ControlSize.LARGE -> typography.titleMedium
        ControlSize.EXTRA_LARGE -> typography.headlineSmall
        else -> typography.labelLarge
    }

/** A field's text style by control size, or the app's point size. */
internal fun fieldTextStyle(typography: Typography, size: Int, fontSize: Float?): TextStyle {
    val base = when (size) {
        ControlSize.MINI, ControlSize.SMALL -> typography.bodyMedium
        ControlSize.LARGE, ControlSize.EXTRA_LARGE -> typography.titleMedium
        else -> typography.bodyLarge
    }
    return if (fontSize != null && fontSize > 0f) base.copy(fontSize = fontSize.sp) else base
}

/** The app's weight (100 to 900) on `style`, when it set one. */
internal fun TextStyle.weighted(weight: Int?): TextStyle =
    if (weight != null && weight in 1..1000) copy(fontWeight = FontWeight(weight)) else this

internal fun ControlNode.float(prop: Int): Float? = props[prop] as? Float

internal fun ControlNode.strings(prop: Int): List<String> {
    val value = props[prop] as? List<*> ?: return emptyList()
    return value.filterIsInstance<String>()
}

internal fun ControlNode.bools(prop: Int): BooleanArray? = props[prop] as? BooleanArray

@Suppress("UNCHECKED_CAST")
internal fun ControlNode.doubleRange(prop: Int): ClosedFloatingPointRange<Double>? =
    props[prop] as? ClosedFloatingPointRange<Double>

/**
 * The range at [prop] as ordered, non-NaN bounds, falling back to [min] and [max]. Rust orders
 * ranges already; this keeps a bad one from reaching `coerceIn`, which throws on it.
 */
internal fun ControlNode.orderedRange(prop: Int, min: Double, max: Double): Pair<Double, Double> =
    Ranges.ordered(doubleRange(prop), min, max)

internal object Ranges {
    fun ordered(range: ClosedFloatingPointRange<Double>?, min: Double, max: Double): Pair<Double, Double> {
        val start = range?.start?.takeUnless { it.isNaN() } ?: min
        val end = range?.endInclusive?.takeUnless { it.isNaN() } ?: max
        return if (start <= end) start to end else end to start
    }

    /** [value] in [min]..[max] without throwing: NaN, or an inverted range, answers [min]. */
    fun clamp(value: Double, min: Double, max: Double): Double =
        if (value.isNaN() || !(min <= max)) min else value.coerceIn(min, max)
}

internal fun ControlNode.intRange(prop: Int): IntRange? = props[prop] as? IntRange

internal fun ControlNode.enabled(): Boolean = bool(Prop.ENABLED, true)

/** The name TalkBack reads: the app's, else the form row's title Rust passed on. */
internal fun ControlNode.label(): String? = string(Prop.ACCESSIBILITY_LABEL)

internal fun Modifier.described(label: String?): Modifier =
    if (label != null) semantics { contentDescription = label } else this

/** A Material Symbols glyph by name, `size` square, in the content colour unless `tint` is given. */
@Composable
internal fun SymbolIcon(name: String?, size: Dp, modifier: Modifier = Modifier, tint: Color = Color.Unspecified) {
    val vector = name?.let(Symbols::vector) ?: return
    if (tint == Color.Unspecified) {
        Icon(vector, contentDescription = null, modifier = modifier.size(size))
    } else {
        Icon(vector, contentDescription = null, modifier = modifier.size(size), tint = tint)
    }
}

/** Rust's colour roles (`controls/colors.rs`): the role in the low byte, alpha percent above. */
internal fun ColorScheme.role(style: Int): Color {
    val base = when (style and 0xff) {
        0 -> onSurface
        1 -> onSurfaceVariant
        2 -> primary
        3 -> onPrimary
        4 -> secondaryContainer
        5 -> onSecondaryContainer
        6 -> tertiaryContainer
        7 -> surface
        8 -> surfaceContainerLowest
        9 -> surfaceContainer
        10 -> surfaceContainerHigh
        11 -> surfaceContainerHighest
        12 -> outlineVariant
        13 -> error
        14 -> scrim
        else -> onSurface
    }
    val alpha = (style shr 8 and 0xff).coerceIn(0, 100)
    return base.copy(alpha = base.alpha * alpha / 100f)
}

/**
 * The colour a label, symbol or rule draws in: a scheme role (`STYLE`), else a fixed light and
 * dark pair (`COLOR`, `TINT`), else `fallback`.
 */
internal fun ControlNode.ink(scheme: ColorScheme, dark: Boolean, fallback: Color): Color {
    (props[Prop.STYLE] as? Int)?.let { return scheme.role(it) }
    val light = props[Prop.COLOR] as? Int
    val night = props[Prop.TINT] as? Int
    val argb = if (dark) night ?: light else light ?: night
    return if (argb != null) Color(argb) else fallback
}

/** Haptics with the API 34 constants Expressive asks for, and their closest earlier ones. */
internal object Haptics {
    private val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

    fun toggle(view: View, on: Boolean) {
        view.performHapticFeedback(
            if (modern) {
                if (on) HapticFeedbackConstants.TOGGLE_ON else HapticFeedbackConstants.TOGGLE_OFF
            } else {
                HapticFeedbackConstants.CONTEXT_CLICK
            },
        )
    }

    /** A segment, menu row or detent. */
    fun tick(view: View) {
        view.performHapticFeedback(
            if (modern) HapticFeedbackConstants.SEGMENT_TICK else HapticFeedbackConstants.CLOCK_TICK,
        )
    }

    /** Each step of a stepped slider or a repeating stepper. */
    fun detent(view: View) {
        view.performHapticFeedback(
            if (modern) HapticFeedbackConstants.SEGMENT_FREQUENT_TICK else HapticFeedbackConstants.CLOCK_TICK,
        )
    }

    /** A swipe crossing the point where letting go acts. */
    fun threshold(view: View) {
        view.performHapticFeedback(
            if (modern) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE else HapticFeedbackConstants.CONTEXT_CLICK,
        )
    }

    fun press(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
    }

    fun longPress(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
    }

    fun confirm(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
    }

    fun reject(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.REJECT)
    }
}
