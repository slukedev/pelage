@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.controls

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledIconToggleButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.FilledTonalToggleButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedIconButton
import androidx.compose.material3.OutlinedIconToggleButton
import androidx.compose.material3.OutlinedToggleButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/**
 * `native_button`: the Material 3 Expressive button Rust's rules picked. Corners morph toward
 * the pressed shape on touch (the theme's spatial spring), the ripple starts in the same frame,
 * and a toggle (`ON` set) flips at once with the toggle haptic, the app's answer winning after.
 */
@Composable
internal fun ButtonControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val kind = node.int(Prop.BUTTON_KIND, ButtonKind.TONAL)
    val on = node.props[Prop.ON] as? Boolean
    val view = LocalView.current
    val click = { host.sendTap(node) }
    val toggle = { checked: Boolean ->
        node.props[Prop.ON] = checked
        Haptics.toggle(view, checked)
        host.sendBool(node, checked)
    }
    val title = node.string(Prop.TITLE).orEmpty()
    val label = node.label() ?: if (ButtonKind.isIcon(kind)) title.ifEmpty { null } else null
    Box(modifier, contentAlignment = Alignment.Center) {
        val inner = Modifier.described(label)
        when (kind) {
            ButtonKind.ICON, ButtonKind.FILLED_ICON, ButtonKind.TONAL_ICON, ButtonKind.OUTLINED_ICON,
            ButtonKind.HELP, ButtonKind.DISCLOSURE,
            -> IconFace(node, kind, on, click, toggle, inner)
            ButtonKind.CHIP -> ChipFace(node, on, click, toggle, inner)
            else -> TextFace(node, kind, on, click, toggle, inner)
        }
    }
}

@Composable
private fun TextFace(
    node: ControlNode,
    kind: Int,
    on: Boolean?,
    click: () -> Unit,
    toggle: (Boolean) -> Unit,
    modifier: Modifier,
) {
    val size = node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR)
    val height = buttonHeight(size)
    val enabled = node.enabled()
    val fill = Modifier.fillMaxWidth().heightIn(min = height).then(modifier)
    val padding = ButtonDefaults.contentPaddingFor(height)
    val content: @Composable RowScope.() -> Unit = { ButtonLabel(node, kind, height, on == true) }
    if (on != null) {
        val shapes = ToggleButtonDefaults.shapesFor(height)
        when (kind) {
            ButtonKind.FILLED ->
                ToggleButton(on, toggle, fill, enabled = enabled, shapes = shapes, contentPadding = padding, content = content)
            ButtonKind.OUTLINED ->
                OutlinedToggleButton(on, toggle, fill, enabled = enabled, shapes = shapes, contentPadding = padding, content = content)
            else ->
                FilledTonalToggleButton(on, toggle, fill, enabled = enabled, shapes = shapes, contentPadding = padding, content = content)
        }
        return
    }
    val shapes = ButtonDefaults.shapesFor(height)
    val destructive = node.bool(Prop.DESTRUCTIVE, false)
    when (kind) {
        ButtonKind.FILLED -> Button(
            click, shapes, fill, enabled,
            colors = if (destructive) destructiveFilled() else ButtonDefaults.buttonColors(),
            contentPadding = padding, content = content,
        )
        ButtonKind.OUTLINED -> OutlinedButton(
            click, shapes, fill, enabled,
            colors = if (destructive) destructiveText() else ButtonDefaults.outlinedButtonColors(),
            contentPadding = padding, content = content,
        )
        ButtonKind.TEXT, ButtonKind.PUSH_DISCLOSURE -> TextButton(
            click, shapes, fill, enabled,
            colors = if (destructive) destructiveText() else ButtonDefaults.textButtonColors(),
            contentPadding = padding, content = content,
        )
        else -> FilledTonalButton(
            click, shapes, fill, enabled,
            colors = if (destructive) destructiveTonal() else ButtonDefaults.filledTonalButtonColors(),
            contentPadding = padding, content = content,
        )
    }
}

@Composable
private fun destructiveFilled(): ButtonColors = ButtonDefaults.buttonColors(
    containerColor = MaterialTheme.colorScheme.error,
    contentColor = MaterialTheme.colorScheme.onError,
)

@Composable
private fun destructiveTonal(): ButtonColors = ButtonDefaults.filledTonalButtonColors(
    containerColor = MaterialTheme.colorScheme.errorContainer,
    contentColor = MaterialTheme.colorScheme.onErrorContainer,
)

@Composable
private fun destructiveText(): ButtonColors =
    ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)

/** The title in the size's label style, with the leading or trailing symbol Material spaces. */
@Composable
private fun RowScope.ButtonLabel(node: ControlNode, kind: Int, height: Dp, open: Boolean) {
    val size = node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR)
    val style = buttonTextStyle(MaterialTheme.typography, size)
        .let { base -> node.float(Prop.FONT_SIZE)?.let { base.copy(fontSize = it.sp) } ?: base }
        .weighted(node.props[Prop.FONT_WEIGHT] as? Int)
    val icon = ButtonDefaults.iconSizeFor(height)
    val leading = node.string(Prop.SYMBOL)
    val trailing = if (kind == ButtonKind.PUSH_DISCLOSURE) "expand_more" else node.string(Prop.TRAILING_SYMBOL)
    if (leading != null) {
        SymbolIcon(leading, icon)
        Spacer(Modifier.width(ButtonDefaults.IconSpacing))
    }
    Text(
        node.string(Prop.TITLE).orEmpty(),
        style = style,
        maxLines = 1,
        softWrap = false,
        overflow = TextOverflow.Ellipsis,
    )
    if (trailing != null) {
        Spacer(Modifier.width(ButtonDefaults.IconSpacing))
        val turn by animateFloatAsState(
            if (open && kind == ButtonKind.PUSH_DISCLOSURE) 180f else 0f,
            MaterialTheme.motionScheme.fastSpatialSpec(),
            label = "disclosure",
        )
        SymbolIcon(trailing, icon, Modifier.rotate(turn))
    }
}

@Composable
private fun IconFace(
    node: ControlNode,
    kind: Int,
    on: Boolean?,
    click: () -> Unit,
    toggle: (Boolean) -> Unit,
    modifier: Modifier,
) {
    val enabled = node.enabled()
    val size = node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR)
    val square = node.float(Prop.SQUARE)
    val side = square?.dp ?: buttonHeight(size)
    val iconSize = iconSizeFor(side)
    val sized = Modifier.size(side).then(modifier)
    val symbol = when (kind) {
        ButtonKind.HELP -> "help"
        ButtonKind.DISCLOSURE -> "expand_more"
        else -> node.string(Prop.SYMBOL) ?: node.string(Prop.TRAILING_SYMBOL)
    }
    val turn by animateFloatAsState(
        if (kind == ButtonKind.DISCLOSURE && on == true) 180f else 0f,
        MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "disclosure",
    )
    val glyph: @Composable () -> Unit = { SymbolIcon(symbol, iconSize, Modifier.rotate(turn)) }
    if (on != null && kind != ButtonKind.DISCLOSURE) {
        val shapes = IconButtonDefaults.toggleableShapes()
        when (kind) {
            ButtonKind.FILLED_ICON -> FilledIconToggleButton(on, toggle, shapes, sized, enabled, content = glyph)
            ButtonKind.TONAL_ICON -> FilledTonalIconToggleButton(on, toggle, shapes, sized, enabled, content = glyph)
            ButtonKind.OUTLINED_ICON -> OutlinedIconToggleButton(on, toggle, shapes, sized, enabled, content = glyph)
            else -> IconToggleButton(on, toggle, shapes, sized, enabled, content = glyph)
        }
        return
    }
    val onClick = if (kind == ButtonKind.DISCLOSURE && on != null) ({ toggle(!on) }) else click
    val shapes = IconButtonDefaults.shapes()
    when (kind) {
        ButtonKind.FILLED_ICON -> FilledIconButton(onClick, shapes, sized, enabled, content = glyph)
        ButtonKind.TONAL_ICON -> FilledTonalIconButton(onClick, shapes, sized, enabled, content = glyph)
        ButtonKind.OUTLINED_ICON -> OutlinedIconButton(onClick, shapes, sized, enabled, content = glyph)
        else -> IconButton(onClick, shapes, sized, enabled, content = glyph)
    }
}

/** Material 3 Expressive's icon button icon sizes, XS to XL. */
private fun iconSizeFor(side: Dp): Dp =
    when {
        side <= 32.dp -> 20.dp
        side <= 64.dp -> 24.dp
        side <= 104.dp -> 32.dp
        else -> 40.dp
    }

@Composable
private fun ChipFace(
    node: ControlNode,
    on: Boolean?,
    click: () -> Unit,
    toggle: (Boolean) -> Unit,
    modifier: Modifier,
) {
    val title: @Composable () -> Unit = { Text(node.string(Prop.TITLE).orEmpty(), maxLines = 1) }
    val symbol = node.string(Prop.SYMBOL) ?: node.string(Prop.TRAILING_SYMBOL)
    val icon: (@Composable () -> Unit)? = symbol?.let { { SymbolIcon(it, 18.dp) } }
    if (on != null) {
        FilterChip(on, { toggle(!on) }, title, modifier, node.enabled(), leadingIcon = icon)
    } else {
        AssistChip(click, title, modifier, node.enabled(), leadingIcon = icon)
    }
}
