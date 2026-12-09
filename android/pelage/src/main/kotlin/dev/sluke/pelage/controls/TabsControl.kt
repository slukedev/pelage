package dev.sluke.pelage.controls

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode

/** Tab logic, kept pure for tests. */
internal object Tabs {
    /** The tab the row underlines: the one Rust picked, or the first when it is out of range. */
    fun selected(sent: Int, count: Int): Int = if (sent in 0 until count) sent else 0

    /** Whether a tab takes taps: the row is enabled and the tab is not switched off alone. */
    fun enabled(row: Boolean, tabs: BooleanArray?, index: Int): Boolean =
        row && tabs?.getOrNull(index) != false
}

/**
 * `native_tabs`: Material 3's primary tab row. The indicator moves to a tab as soon as it is
 * tapped, before the app answers, and the pick plays the segment tick. A symbol sits above
 * its title.
 */
@Composable
internal fun TabsControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val titles = node.strings(Prop.ITEMS)
    val symbols = node.strings(Prop.SYMBOLS)
    val count = maxOf(titles.size, symbols.size)
    if (count == 0) return
    val selected = Tabs.selected(node.int(Prop.SELECTED_INDEX, 0), count)
    val enabled = node.enabled()
    val tabsEnabled = node.bools(Prop.SEGMENTS_ENABLED)
    val view = LocalView.current
    PrimaryTabRow(selectedTabIndex = selected, modifier = modifier.described(node.label())) {
        for (index in 0 until count) {
            val title = titles.getOrNull(index).orEmpty()
            val symbol = symbols.getOrNull(index)?.takeIf { Symbols.has(it) }
            Tab(
                selected = index == selected,
                onClick = {
                    if (index != selected) {
                        node.props[Prop.SELECTED_INDEX] = index
                        Haptics.tick(view)
                        host.sendInt(node, index.toLong())
                    }
                },
                enabled = Tabs.enabled(enabled, tabsEnabled, index),
                text = if (title.isNotEmpty()) {
                    { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall) }
                } else {
                    null
                },
                icon = symbol?.let { { SymbolIcon(it, 24.dp) } },
            )
        }
    }
}
