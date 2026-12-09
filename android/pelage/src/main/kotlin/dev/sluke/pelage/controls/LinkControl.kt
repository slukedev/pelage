package dev.sluke.pelage.controls

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode

/** The alpha Material dims disabled content to. */
private const val DISABLED_ALPHA = 0.38f

/** Link logic, kept pure for tests. */
internal object Links {
    /** The link's colour: the scheme's primary, dimmed as Material dims disabled text. */
    fun ink(primary: Color, enabled: Boolean): Color = if (enabled) primary else primary.copy(alpha = DISABLED_ALPHA)
}

/**
 * `native_link`: underlined text in the primary colour, as Compose draws a text link, so
 * TalkBack reads it as a link and the keyboard reaches it. Pressed, hovered and focused it
 * gains the scheme's state tint. A disabled link is plain dimmed text.
 */
@Composable
internal fun LinkControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val title = node.string(Prop.TITLE).orEmpty()
    val enabled = node.enabled()
    val primary = MaterialTheme.colorScheme.primary
    val style = fieldTextStyle(MaterialTheme.typography, node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR), null)
    val label = node.label()
    val text = if (enabled) {
        val base = SpanStyle(color = primary, textDecoration = TextDecoration.Underline)
        val tint = SpanStyle(
            color = primary,
            textDecoration = TextDecoration.Underline,
            background = primary.copy(alpha = 0.12f),
        )
        buildAnnotatedString {
            withLink(
                LinkAnnotation.Clickable(
                    tag = "link",
                    styles = TextLinkStyles(style = base, focusedStyle = tint, hoveredStyle = tint, pressedStyle = tint),
                ) { host.sendTap(node) },
            ) { append(title) }
        }
    } else {
        buildAnnotatedString { append(title) }
    }
    Box(
        modifier.minimumInteractiveComponentSize().semantics { if (label != null) contentDescription = label },
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 4.dp),
            style = style,
            color = if (enabled) LocalContentColor.current else Links.ink(primary, false),
            maxLines = 1,
        )
    }
}
