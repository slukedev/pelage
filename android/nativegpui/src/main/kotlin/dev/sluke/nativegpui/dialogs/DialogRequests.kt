@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)

package dev.sluke.nativegpui.dialogs

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** The dialogs node's `Style` values, as `dialogs.rs` numbers them. */
private const val OPEN_ONE = 0
private const val OPEN_MANY = 1
private const val SAVE = 2
private const val COLOR = 3

/**
 * Opens each picker or colour sheet the app asked for, once per request, and answers Rust with
 * the request's serial and one line per pick.
 */
@Composable
internal fun DialogRequests(host: ControlHost) {
    val node = host.dialogs ?: return
    val serial = (node.props[Prop.OPEN_SERIAL] as? Long) ?: 0L
    var handled by remember { mutableLongStateOf(0L) }
    var sheet by remember { mutableLongStateOf(0L) }
    val style = node.int(Prop.STYLE, OPEN_ONE)
    @Suppress("UNCHECKED_CAST")
    val types = node.props[Prop.ITEMS] as? List<String> ?: emptyList()
    val name = node.string(Prop.TITLE).orEmpty()
    LaunchedEffect(serial) {
        if (serial == 0L || serial == handled) return@LaunchedEffect
        handled = serial
        val answer = { picks: List<String> -> reply(host, node, serial, picks) }
        val pickers = host.pickers
        when {
            style == COLOR -> sheet = serial
            pickers == null -> answer(listOf("unavailable:no activity to show a picker"))
            style == SAVE -> pickers.save(name, types, answer)
            else -> pickers.open(style == OPEN_MANY, types, answer)
        }
    }
    if (sheet != 0L) {
        ColorSheet(
            onPick = { color ->
                reply(host, node, sheet, listOf("color:%08x".format(color.toArgb())))
                sheet = 0L
            },
            onDismiss = {
                reply(host, node, sheet, emptyList())
                sheet = 0L
            },
        )
    }
}

private fun reply(host: ControlHost, node: ControlNode, serial: Long, picks: List<String>) {
    host.sendText(node, (listOf(serial.toString()) + picks).joinToString("\n"))
}

/** A Material colour sheet: the theme's own roles first, then a spread of tones. */
@Composable
private fun ColorSheet(onPick: (Color) -> Unit, onDismiss: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val roles = listOf(scheme.primary, scheme.secondary, scheme.tertiary, scheme.error)
    val view = LocalView.current
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.padding(start = 24.dp, end = 24.dp, bottom = 32.dp)) {
            Text("Colour", style = MaterialTheme.typography.titleLarge)
            FlowRow(
                Modifier.padding(top = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                for (color in roles + PALETTE) {
                    Box(
                        Modifier
                            .size(48.dp)
                            .background(color, CircleShape)
                            .border(1.dp, scheme.outlineVariant, CircleShape)
                            .semantics { contentDescription = "#%06X".format(color.toArgb() and 0xffffff) }
                            .clickable {
                                view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                                onPick(color)
                            },
                    )
                }
            }
        }
    }
}

private val PALETTE = listOf(
    Color(0xFFB3261E), Color(0xFFE8710A), Color(0xFFF9AB00), Color(0xFF1E8E3E),
    Color(0xFF12B5CB), Color(0xFF1A73E8), Color(0xFF6750A4), Color(0xFFD01884),
    Color(0xFF795548), Color(0xFF5F6368), Color(0xFF000000), Color(0xFFFFFFFF),
)
