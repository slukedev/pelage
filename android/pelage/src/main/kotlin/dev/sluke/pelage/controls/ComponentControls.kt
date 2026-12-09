@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.controls

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SplitButtonDefaults
import androidx.compose.material3.SplitButtonLayout
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.BatchMenuEntry
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import kotlin.math.ceil

/** Rust's `BannerSeverity`, and the glyph and colours each shows. */
internal object Severity {
    const val INFORMATIONAL = 0
    const val SUCCESS = 1
    const val WARNING = 2
    const val ERROR = 3

    fun symbol(severity: Int): String =
        when (severity) {
            SUCCESS -> "check_circle"
            WARNING, ERROR -> "warning"
            else -> "info"
        }

    /** Container, content and icon colours: the error container for an error, else a tonal surface. */
    fun colors(scheme: ColorScheme, severity: Int): Triple<Color, Color, Color> =
        when (severity) {
            ERROR -> Triple(scheme.errorContainer, scheme.onErrorContainer, scheme.onErrorContainer)
            SUCCESS -> Triple(scheme.surfaceContainerHigh, scheme.onSurface, scheme.primary)
            WARNING -> Triple(scheme.surfaceContainerHigh, scheme.onSurface, scheme.tertiary)
            else -> Triple(scheme.surfaceContainerHigh, scheme.onSurface, scheme.onSurfaceVariant)
        }
}

/**
 * The banner's geometry in dp, shared by the composable and `Metrics`: the severity icon, the
 * text in up to three lines, and the button beside the text, or under it at the end once the
 * two no longer fit on one line.
 */
internal object BannerLayout {
    const val START = 16f
    /** The button's own padding finishes the end edge, as in Material's banners. */
    const val END = 8f
    const val ICON = 24f
    const val ICON_GAP = 16f
    const val BUTTON_GAP = 8f
    const val BUTTON_HEIGHT = 40f
    const val ROW_MIN = 56f
    const val TEXT_PAD_Y = 16f
    const val STACK_GAP = 4f
    const val STACK_BOTTOM = 8f
    const val LINES = 3

    /** Horizontal padding inside the button, either side. */
    const val BUTTON_PAD_X = 12f

    fun buttonWidth(label: Float): Float = BUTTON_PAD_X + label + BUTTON_PAD_X

    /** Whether the button goes under the text: it does not fit beside the text on one line. */
    fun stacked(width: Float, text: Float, button: Float?): Boolean =
        button != null && START + ICON + ICON_GAP + text + BUTTON_GAP + button + END > width

    /** The width the text wraps in. */
    fun textWidth(width: Float, button: Float?, stacked: Boolean): Float {
        val beside = if (button != null && !stacked) BUTTON_GAP + button else 0f
        return maxOf(0f, width - START - ICON - ICON_GAP - beside - END)
    }

    fun height(text: Float, stacked: Boolean, hasButton: Boolean): Float =
        if (stacked) {
            TEXT_PAD_Y + text + STACK_GAP + BUTTON_HEIGHT + STACK_BOTTOM
        } else {
            maxOf(ROW_MIN, text + 2 * TEXT_PAD_Y, if (hasButton) BUTTON_HEIGHT + 16f else 0f)
        }
}

/**
 * `native_banner`: a tonal strip with the severity's icon, the text and one button, announced
 * politely as it appears. Rust grows the frame as it slides open, so the strip is drawn at its
 * full height against the frame's bottom edge and clipped.
 */
@Composable
internal fun BannerControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val severity = node.int(Prop.SEVERITY, Severity.INFORMATIONAL)
    val title = node.string(Prop.TITLE).orEmpty()
    val action = node.string(Prop.ACTION_TITLE)
    val suggested = node.bool(Prop.IS_DEFAULT, false)
    val (container, content, iconTint) = Severity.colors(MaterialTheme.colorScheme, severity)
    val textStyle = MaterialTheme.typography.bodyMedium
    val buttonStyle = MaterialTheme.typography.labelLarge
    val measurer = rememberTextMeasurer()
    Box(modifier.clipToBounds(), contentAlignment = Alignment.BottomStart) {
        BoxWithConstraints(Modifier.fillMaxWidth().wrapContentHeight(Alignment.Bottom, unbounded = true)) {
            val width = maxWidth.value
            val density = androidx.compose.ui.platform.LocalDensity.current.density
            val textWidth = ceil(measurer.measure(title, textStyle, maxLines = 1, softWrap = false).size.width / density)
            val buttonWidth = action?.let {
                BannerLayout.buttonWidth(ceil(measurer.measure(it, buttonStyle, maxLines = 1, softWrap = false).size.width / density))
            }
            val stacked = BannerLayout.stacked(width, textWidth, buttonWidth)
            Surface(
                color = container,
                contentColor = content,
                modifier = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
            ) {
                val text: @Composable (Modifier) -> Unit = { textModifier ->
                    Text(title, textModifier, style = textStyle, maxLines = BannerLayout.LINES, overflow = TextOverflow.Ellipsis)
                }
                val button: @Composable () -> Unit = {
                    if (action != null) BannerButton(action, suggested, severity) { host.sendTap(node) }
                }
                if (stacked) {
                    Column(
                        Modifier.padding(
                            start = BannerLayout.START.dp,
                            top = BannerLayout.TEXT_PAD_Y.dp,
                            end = BannerLayout.END.dp,
                            bottom = BannerLayout.STACK_BOTTOM.dp,
                        ),
                    ) {
                        Row(verticalAlignment = Alignment.Top) {
                            SymbolIcon(Severity.symbol(severity), BannerLayout.ICON.dp, tint = iconTint)
                            Spacer(Modifier.width(BannerLayout.ICON_GAP.dp))
                            text(Modifier.weight(1f))
                        }
                        Spacer(Modifier.height(BannerLayout.STACK_GAP.dp))
                        Box(Modifier.align(Alignment.End)) { button() }
                    }
                } else {
                    Row(
                        Modifier
                            .heightIn(min = BannerLayout.ROW_MIN.dp)
                            .padding(start = BannerLayout.START.dp, end = BannerLayout.END.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SymbolIcon(Severity.symbol(severity), BannerLayout.ICON.dp, tint = iconTint)
                        Spacer(Modifier.width(BannerLayout.ICON_GAP.dp))
                        text(Modifier.weight(1f).padding(vertical = BannerLayout.TEXT_PAD_Y.dp))
                        if (action != null) {
                            Spacer(Modifier.width(BannerLayout.BUTTON_GAP.dp))
                            button()
                        }
                    }
                }
            }
        }
    }
}

/** A text button, or a tonal one when suggested; both with the same padding `Metrics` sizes. */
@Composable
private fun BannerButton(label: String, suggested: Boolean, severity: Int, click: () -> Unit) {
    val padding = PaddingValues(horizontal = BannerLayout.BUTTON_PAD_X.dp)
    val height = Modifier.heightIn(min = BannerLayout.BUTTON_HEIGHT.dp)
    val scheme = MaterialTheme.colorScheme
    val face: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
        Text(label, maxLines = 1, softWrap = false)
    }
    if (suggested) {
        val colors = if (severity == Severity.ERROR) {
            ButtonDefaults.filledTonalButtonColors(containerColor = scheme.error, contentColor = scheme.onError)
        } else {
            ButtonDefaults.filledTonalButtonColors()
        }
        FilledTonalButton(click, ButtonDefaults.shapes(), height, colors = colors, contentPadding = padding, content = face)
    } else {
        val colors = if (severity == Severity.ERROR) {
            ButtonDefaults.textButtonColors(contentColor = scheme.onErrorContainer)
        } else {
            ButtonDefaults.textButtonColors()
        }
        TextButton(click, ButtonDefaults.shapes(), height, colors = colors, contentPadding = padding, content = face)
    }
}

/** The status page's spacing and sizes in dp, regular and compact. */
internal object StatusPageLayout {
    fun icon(compact: Boolean): Float = if (compact) 48f else 72f
    fun margin(compact: Boolean): Float = if (compact) 16f else 32f
    const val ICON_GAP = 16f
    const val TEXT_GAP = 8f
    const val ACTION_GAP = 24f
    const val MAX_WIDTH = 480f
}

/**
 * `native_status_page`: Material's empty state, centered in the frame and scrolling when the
 * frame is too short: the symbol in the on-surface-variant colour, the title as a heading, the
 * description and a filled button.
 */
@Composable
internal fun StatusPageControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val compact = node.bool(Prop.COMPACT, false)
    val symbol = node.string(Prop.SYMBOL)
    val description = node.string(Prop.DESCRIPTION)
    val action = node.string(Prop.ACTION_TITLE)
    val scheme = MaterialTheme.colorScheme
    val typography = MaterialTheme.typography
    BoxWithConstraints(modifier) {
        val tall = maxHeight
        Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = tall)
                    .padding(horizontal = 24.dp, vertical = StatusPageLayout.margin(compact).dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                val column = Modifier.widthIn(max = StatusPageLayout.MAX_WIDTH.dp)
                if (symbol != null) {
                    SymbolIcon(symbol, StatusPageLayout.icon(compact).dp, tint = scheme.onSurfaceVariant)
                    Spacer(Modifier.height(StatusPageLayout.ICON_GAP.dp))
                }
                Text(
                    node.string(Prop.TITLE).orEmpty(),
                    column.semantics { heading() },
                    color = scheme.onSurface,
                    style = if (compact) typography.titleLarge else typography.headlineSmall,
                    textAlign = TextAlign.Center,
                )
                if (description != null) {
                    Spacer(Modifier.height(StatusPageLayout.TEXT_GAP.dp))
                    Text(
                        description,
                        column,
                        color = scheme.onSurfaceVariant,
                        style = typography.bodyMedium,
                        textAlign = TextAlign.Center,
                    )
                }
                if (action != null) {
                    Spacer(Modifier.height(StatusPageLayout.ACTION_GAP.dp))
                    Button({ host.sendTap(node) }, ButtonDefaults.shapes()) { Text(action, maxLines = 1) }
                }
            }
        }
    }
}

/**
 * `native_split_button`: Material 3 Expressive's split button. The leading half runs the
 * action; the trailing half is checked while its menu is open, its chevron turning with the
 * motion scheme. Filled when suggested, tonal otherwise. A pick reports its depth-first index.
 */
@Composable
internal fun SplitButtonControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    @Suppress("UNCHECKED_CAST")
    val entries = node.props[Prop.MENU] as? List<BatchMenuEntry> ?: emptyList()
    val rows = remember(entries) { MenuRows.of(entries) }
    val enabled = node.enabled()
    val filled = node.bool(Prop.IS_DEFAULT, false)
    val title = node.string(Prop.TITLE).orEmpty()
    val symbol = node.string(Prop.SYMBOL)
    var expanded by remember { mutableStateOf(false) }
    var path by remember { mutableStateOf(emptyList<MenuRow>()) }
    val view = LocalView.current
    val close = {
        expanded = false
        path = emptyList()
    }
    val pick = { index: Int ->
        Haptics.tick(view)
        close()
        host.sendMenuPick(node, index)
    }
    val turn by animateFloatAsState(
        if (expanded) 180f else 0f,
        MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "split",
    )
    val label = node.label()
    val face: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
        if (symbol != null) {
            SymbolIcon(symbol, SplitButtonDefaults.LeadingIconSize)
            Spacer(Modifier.width(ButtonDefaults.IconSpacing))
        }
        Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    val chevron: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
        SymbolIcon("expand_more", SplitButtonDefaults.TrailingIconSize, Modifier.rotate(turn))
    }
    val more = Modifier.semantics { contentDescription = "More options" }
    val open = { checked: Boolean -> if (rows.isNotEmpty()) expanded = checked }
    Box(modifier, contentAlignment = Alignment.CenterStart) {
        Box {
            SplitButtonLayout(
                leadingButton = {
                    val described = Modifier.described(label)
                    if (filled) {
                        SplitButtonDefaults.LeadingButton({ host.sendTap(node) }, described, enabled, content = face)
                    } else {
                        SplitButtonDefaults.TonalLeadingButton({ host.sendTap(node) }, described, enabled, content = face)
                    }
                },
                trailingButton = {
                    if (filled) {
                        SplitButtonDefaults.TrailingButton(expanded, open, more, enabled, content = chevron)
                    } else {
                        SplitButtonDefaults.TonalTrailingButton(expanded, open, more, enabled, content = chevron)
                    }
                },
            )
            DropdownMenu(expanded = expanded, onDismissRequest = close) {
                MenuItems(rows, -1, path, { path = it }, pick)
            }
        }
    }
}
