@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.host

import android.content.Context
import android.text.format.DateFormat
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.SplitButtonDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.WavyProgressIndicatorDefaults
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.feedback.FeedbackMetrics
import dev.sluke.pelage.controls.BannerLayout
import dev.sluke.pelage.controls.ButtonKind
import dev.sluke.pelage.controls.ControlSize
import dev.sluke.pelage.controls.DateKind
import dev.sluke.pelage.controls.Dates
import dev.sluke.pelage.controls.Levels
import dev.sluke.pelage.controls.TextViews
import dev.sluke.pelage.controls.WellStyle
import dev.sluke.pelage.controls.buttonHeight
import dev.sluke.pelage.controls.buttonTextStyle
import dev.sluke.pelage.controls.fieldTextStyle
import dev.sluke.pelage.controls.labelStyle
import dev.sluke.pelage.controls.spinnerSize
import dev.sluke.pelage.controls.weighted
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.time.LocalDate
import java.time.LocalTime
import kotlin.math.ceil

/**
 * Fitting sizes for hosted controls, asked by Rust while GPUI lays out (`measureControl`). Sizes
 * are dp packed as two 1/64 dp integers, width in the high word; -1 means unknown.
 *
 * Text-bearing controls measure with the same text engine, typography and Material paddings the
 * composable draws with, at the current density and font scale, so a label never clips at 200%.
 * Props are the UTF-8 fields Rust's `fields` joins with U+001F.
 */
object Metrics {
    /** M3 switch: a 52 x 32 dp track (Material's switch tokens) in a 48 dp touch target. */
    private const val SWITCH_WIDTH = 52f
    private const val SWITCH_HEIGHT = 32f
    private const val TOUCH_TARGET = 48f

    private val typography = Typography()
    private var measurer: Pair<List<Any>, TextMeasurer>? = null

    fun measure(kind: Int, props: ByteBuffer?): Long =
        when (kind) {
            Kind.SWITCH -> pack(SWITCH_WIDTH, maxOf(SWITCH_HEIGHT, TOUCH_TARGET))
            Kind.SNACKBAR -> FeedbackMetrics.snackbar(props)
            else -> -1L
        }

    fun measure(context: Context, kind: Int, props: ByteBuffer?): Long {
        if (kind == Kind.SWITCH || kind == Kind.SNACKBAR) return measure(kind, props)
        val fields = fields(props)
        val text = Text(context)
        return when (kind) {
            Kind.BUTTON -> button(text, fields)
            Kind.CHECKBOX, Kind.RADIO -> titled(text, fields.getOrElse(0) { "" })
            Kind.SEGMENTED -> segmented(text, fields)
            Kind.SLIDER -> if (fields.firstOrNull() == "v") pack(TOUCH_TARGET, 200f) else pack(200f, TOUCH_TARGET)
            Kind.STEPPER -> pack(48f + 2f + 48f, TOUCH_TARGET)
            Kind.PROGRESS -> pack(
                240f,
                if ((fields.firstOrNull()?.toIntOrNull() ?: 2) <= ControlSize.SMALL) {
                    4f
                } else {
                    WavyProgressIndicatorDefaults.LinearContainerHeight.value
                },
            )
            Kind.SPINNER -> spinnerSize(fields.firstOrNull()?.toIntOrNull() ?: 2).value.let { pack(it, it) }
            Kind.LEVEL -> level(fields)
            Kind.TEXT_FIELD, Kind.SECURE_FIELD, Kind.SEARCH_FIELD, Kind.COMBO_BOX -> field(text, fields)
            Kind.TEXT_VIEW -> textView(text, fields)
            Kind.TABS -> tabs(text, fields)
            Kind.LINK -> link(text, fields)
            Kind.POPUP -> popup(text, fields)
            Kind.DATE_PICKER -> date(context, text, fields)
            Kind.COLOR_WELL -> if (fields.firstOrNull()?.toIntOrNull() == WellStyle.EXPANDED) {
                pack(72f, TOUCH_TARGET)
            } else {
                pack(TOUCH_TARGET, TOUCH_TARGET)
            }
            Kind.PATH_CONTROL -> {
                val leaf = text.width(fields.getOrElse(0) { "" }, typography.labelLarge)
                pack(12f + 18f + 8f + leaf + 8f + 18f + 16f, TOUCH_TARGET)
            }
            Kind.LABEL -> label(text, fields)
            Kind.SYMBOL -> pack(24f, 24f)
            Kind.BANNER -> banner(text, fields)
            Kind.SPLIT_BUTTON -> splitButton(text, fields)
            else -> -1L
        }
    }

    fun pack(width: Float, height: Float): Long =
        ((width * 64).toLong() shl 32) or ((height * 64).toLong() and 0xffffffffL)

    fun fields(props: ByteBuffer?): List<String> {
        if (props == null || !props.hasRemaining()) return emptyList()
        return StandardCharsets.UTF_8.decode(props.duplicate()).toString().split('\u001f')
    }

    /** Text sizes in dp at the context's density and font scale. */
    private class Text(context: Context) {
        val density = Density(context)
        val measurer = Metrics.measurerFor(context, density)

        fun width(text: String, style: TextStyle): Float =
            if (text.isEmpty()) 0f else ceil(measurer.measure(text, style, maxLines = 1, softWrap = false).size.width / density.density)

        fun height(style: TextStyle): Float =
            ceil(measurer.measure("Ag", style, maxLines = 1).size.height / density.density)

        /** The height of `text` wrapped to `width` dp, at most `lines` lines. */
        fun wrapped(text: String, style: TextStyle, width: Float, lines: Int): Float {
            val max = (width * density.density).toInt().coerceAtLeast(1)
            val laid = measurer.measure(text, style, maxLines = lines, constraints = Constraints(maxWidth = max))
            return ceil(laid.size.height / density.density)
        }
    }

    /** The font resolver applies the context's bold text adjustment, so that keys it too. */
    private fun measurerFor(context: Context, density: Density): TextMeasurer {
        val key = listOf(density.density, density.fontScale, context.resources.configuration.fontWeightAdjustment)
        measurer?.let { (heldKey, held) -> if (heldKey == key) return held }
        val made = TextMeasurer(createFontFamilyResolver(context), density, LayoutDirection.Ltr, cacheSize = 32)
        measurer = key to made
        return made
    }

    private fun button(text: Text, fields: List<String>): Long {
        val kind = fields.getOrNull(0)?.toIntOrNull() ?: ButtonKind.TONAL
        val title = fields.getOrElse(1) { "" }
        val symbol = fields.getOrElse(2) { "" }
        val size = fields.getOrNull(3)?.toIntOrNull() ?: ControlSize.REGULAR
        val height = buttonHeight(size)
        if (ButtonKind.isIcon(kind)) {
            val side = maxOf(height.value, TOUCH_TARGET)
            return pack(side, side)
        }
        val style = buttonTextStyle(typography, size)
            .let { base -> fields.getOrNull(4)?.toFloatOrNull()?.let { base.copy(fontSize = it.sp) } ?: base }
            .weighted(fields.getOrNull(5)?.toFloatOrNull()?.toInt())
        if (kind == ButtonKind.CHIP) {
            val icon = if (symbol.isNotEmpty()) 18f + 8f else 0f
            return pack(16f + icon + text.width(title, typography.labelLarge) + 16f, TOUCH_TARGET)
        }
        val padding = ButtonDefaults.contentPaddingFor(height)
        val sides = padding.calculateLeftPadding(LayoutDirection.Ltr) + padding.calculateRightPadding(LayoutDirection.Ltr)
        val hasIcon = symbol.isNotEmpty() || kind == ButtonKind.PUSH_DISCLOSURE
        val icon = if (hasIcon) ButtonDefaults.iconSizeFor(height) + ButtonDefaults.IconSpacing else 0.dp
        val width = sides.value + icon.value + text.width(title, style)
        val tall = text.height(style) + padding.calculateTopPadding().value + padding.calculateBottomPadding().value
        return pack(width, maxOf(height.value, tall, TOUCH_TARGET))
    }

    /** A checkbox or radio: the 48 dp target, then the title in `bodyLarge` and its margin. */
    private fun titled(text: Text, title: String): Long {
        if (title.isEmpty()) return pack(TOUCH_TARGET, TOUCH_TARGET)
        val style = typography.bodyLarge
        return pack(TOUCH_TARGET + text.width(title, style) + 12f, maxOf(TOUCH_TARGET, text.height(style)))
    }

    /** Equal segments as wide as the widest, joined by the group's 2 dp gaps. */
    private fun segmented(text: Text, fields: List<String>): Long {
        val titles = fields.getOrElse(0) { "" }.split('\u001e').filter { it.isNotEmpty() }
        val symbols = fields.getOrElse(1) { "" }.split('\u001e').filter { it.isNotEmpty() }
        val count = maxOf(titles.size, symbols.size, 1)
        val style = typography.labelLarge
        val widest = if (symbols.isNotEmpty()) 20f else titles.maxOfOrNull { text.width(it, style) } ?: 0f
        val segment = 16f + widest + 16f
        return pack(count * segment + (count - 1) * 2f, maxOf(TOUCH_TARGET, text.height(style) + 20f))
    }

    private fun level(fields: List<String>): Long {
        val style = fields.getOrNull(0)?.toIntOrNull() ?: 0
        if (style == 0) {
            val stars = fields.getOrNull(1)?.toIntOrNull() ?: Levels.stars(0.0, 5.0)
            return pack(stars * 32f, TOUCH_TARGET)
        }
        return pack(200f, 8f)
    }

    /** Outlined fields: 16 dp above and below the text, at least Material's 56 dp. */
    private fun field(text: Text, fields: List<String>): Long {
        val size = fields.getOrNull(0)?.toIntOrNull() ?: ControlSize.REGULAR
        val style = fieldTextStyle(typography, size, fields.getOrNull(1)?.toFloatOrNull())
        return pack(280f, maxOf(56f, text.height(style) + 32f))
    }

    /** An outlined field as tall as its lines of text, with the same 16 dp above and below. */
    private fun textView(text: Text, fields: List<String>): Long {
        val size = fields.getOrNull(0)?.toIntOrNull() ?: ControlSize.REGULAR
        val style = fieldTextStyle(typography, size, fields.getOrNull(1)?.toFloatOrNull())
        val lines = TextViews.lines(fields.getOrNull(2)?.toIntOrNull() ?: 4)
        return pack(280f, maxOf(56f, lines * text.height(style) + 32f))
    }

    /** Equal tabs as wide as the widest title and its 16 dp sides, at least Material's 90 dp. */
    private fun tabs(text: Text, fields: List<String>): Long {
        val titles = fields.getOrElse(0) { "" }.split('\u001e').filter { it.isNotEmpty() }
        val symbols = fields.getOrElse(1) { "" }.split('\u001e').filter { it.isNotEmpty() }
        val count = maxOf(titles.size, symbols.size, 1)
        val widest = titles.maxOfOrNull { text.width(it, typography.titleSmall) } ?: 24f
        val height = if (symbols.isNotEmpty() && titles.isNotEmpty()) 64f else TOUCH_TARGET
        return pack(count * maxOf(90f, 16f + widest + 16f), height)
    }

    /** The title in body text with 4 dp each side, in a 48 dp touch target. */
    private fun link(text: Text, fields: List<String>): Long {
        val size = fields.getOrNull(1)?.toIntOrNull() ?: ControlSize.REGULAR
        val style = fieldTextStyle(typography, size, null)
        return pack(4f + text.width(fields.getOrElse(0) { "" }, style) + 4f, maxOf(TOUCH_TARGET, text.height(style)))
    }

    private fun popup(text: Text, fields: List<String>): Long {
        val pullDown = fields.getOrNull(0) == "1"
        val titles = fields.getOrElse(1) { "" }.split('\u001e')
        val size = fields.getOrNull(2)?.toIntOrNull() ?: ControlSize.REGULAR
        if (pullDown && fields.getOrNull(4) == "1") return pack(TOUCH_TARGET, TOUCH_TARGET)
        if (pullDown) {
            val style = typography.labelLarge
            val width = 12f + text.width(titles.firstOrNull().orEmpty(), style) + 8f + 18f + 16f
            return pack(width, TOUCH_TARGET)
        }
        val style = fieldTextStyle(typography, size, fields.getOrNull(3)?.toFloatOrNull())
        val widest = titles.maxOfOrNull { text.width(it, style) } ?: 0f
        // 16 dp lead, the text, and the trailing arrow's 48 dp.
        return pack(maxOf(16f + widest + 12f + 48f, 112f), maxOf(56f, text.height(style) + 32f))
    }

    private fun date(context: Context, text: Text, fields: List<String>): Long {
        val style = fields.getOrNull(0)?.toIntOrNull() ?: DateKind.COMPACT
        val elements = fields.getOrNull(1)?.toIntOrNull() ?: DateKind.DATE_TIME
        if (style == DateKind.GRAPHICAL) return pack(360f, 432f)
        val locale = context.resources.configuration.locales[0]
        val label = typography.labelLarge
        // The widest date and time this locale writes: a long month, two-digit days and hours.
        val chip = { sample: String -> 24f + 18f + 8f + text.width(sample, label) + 24f }
        var width = 0f
        if (DateKind.hasDate(elements)) width += chip(Dates.dateText(LocalDate.of(2026, 12, 28), elements, locale))
        if (DateKind.hasTime(elements)) {
            if (width > 0f) width += 8f
            width += chip(Dates.timeText(LocalTime.of(22, 58), DateFormat.is24HourFormat(context), locale))
        }
        return pack(width, maxOf(TOUCH_TARGET, text.height(label) + 20f))
    }

    private fun label(text: Text, fields: List<String>): Long {
        val style = labelStyle(
            typography,
            fields.getOrNull(1)?.toFloatOrNull(),
            fields.getOrNull(2)?.toIntOrNull(),
            fields.getOrNull(3) == "1",
        )
        return pack(text.width(fields.getOrElse(0) { "" }, style), text.height(style))
    }

    /** A banner `width` dp wide: one row, or the button under up to three lines of text. */
    private fun banner(text: Text, fields: List<String>): Long {
        val width = fields.getOrNull(0)?.toFloatOrNull()?.takeIf { it > 0f } ?: return -1L
        val title = fields.getOrElse(1) { "" }
        val action = fields.getOrElse(2) { "" }
        val body = typography.bodyMedium
        val button = action.takeIf { it.isNotEmpty() }?.let { BannerLayout.buttonWidth(text.width(it, typography.labelLarge)) }
        val stacked = BannerLayout.stacked(width, text.width(title, body), button)
        val lines = text.wrapped(title, body, BannerLayout.textWidth(width, button, stacked), BannerLayout.LINES)
        return pack(width, BannerLayout.height(lines, stacked, button != null))
    }

    /** Expressive's small split button: the leading half's padding, icon and text, the 2 dp gap and the trailing half. */
    private fun splitButton(text: Text, fields: List<String>): Long {
        val title = fields.getOrElse(0) { "" }
        val symbol = fields.getOrElse(1) { "" }
        val lead = SplitButtonDefaults.SmallLeadingButtonContentPadding
        val trail = SplitButtonDefaults.SmallTrailingButtonContentPadding
        val icon = if (symbol.isNotEmpty()) SplitButtonDefaults.LeadingIconSize.value + ButtonDefaults.IconSpacing.value else 0f
        val leading = lead.calculateLeftPadding(LayoutDirection.Ltr).value + icon +
            text.width(title, typography.labelLarge) + lead.calculateRightPadding(LayoutDirection.Ltr).value
        val trailing = trail.calculateLeftPadding(LayoutDirection.Ltr).value + SplitButtonDefaults.TrailingIconSize.value +
            trail.calculateRightPadding(LayoutDirection.Ltr).value
        return pack(leading + SplitButtonDefaults.Spacing.value + trailing, TOUCH_TARGET)
    }
}
