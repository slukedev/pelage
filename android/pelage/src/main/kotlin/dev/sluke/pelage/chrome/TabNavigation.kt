@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.chrome

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.Text
import androidx.compose.material3.WideNavigationRail
import androidx.compose.material3.WideNavigationRailItem
import androidx.compose.material3.WideNavigationRailValue
import androidx.compose.material3.rememberWideNavigationRailState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Material's window size classes: a bar below the first, a rail from it, expanded from the last. */
private val MEDIUM = 600.dp
private val LARGE = 1200.dp

/**
 * `NativeNavigation`: Material 3 Expressive's flexible navigation bar along the bottom of a
 * phone-sized window, and from 600 dp a navigation rail at the start, collapsed (icons over
 * labels) until 1200 dp and expanded (icons beside labels) from there; the menu button at its
 * top toggles it. The rail's header holds the page's floating action button. Both are drawn over
 * GPUI's surface, and the room they take reaches Rust as the page's insets. On a pushed page Back,
 * the gesture or the top app bar's arrow, pops it.
 */
@Composable
internal fun TabNavigation(host: ControlHost) {
    val node = host.tabBar
    val ui = host.chromeUi
    if (node == null) {
        SideEffect {
            ui.rail = false
            ui.barHeight = 0f
        }
        return
    }
    @Suppress("UNCHECKED_CAST")
    val fields = node.props[Prop.ITEMS] as? List<String> ?: emptyList()
    val rows = remember(fields) { ChromeModel.tabs(fields) }
    val selected = node.string(Prop.TEXT).orEmpty()
    val covered = sheetCovers(host)
    val pick: (TabRow) -> Unit = { row -> if (!covered) host.sendText(node, row.id, TabChannel.PICK) }
    // The gesture scrubs the pop in Rust and commits it; the top app bar's arrow comes through
    // here too, with no progress.
    val pushed = node.double(Prop.VALUE, 0.0) > 0.0
    PredictiveBackHandler(enabled = pushed && !covered) { progress ->
        try {
            progress.collect { host.sendNumber(node, it.progress.toDouble(), TabChannel.BACK_PROGRESS) }
            host.sendTap(node, TabChannel.BACK)
        } catch (cancelled: CancellationException) {
            host.sendTap(node, TabChannel.BACK_CANCEL)
            throw cancelled
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize().outsideSheet(host)) {
        val rail = maxWidth >= MEDIUM
        SideEffect { ui.rail = rail }
        if (rail) {
            Rail(host, node, rows, selected, maxWidth >= LARGE, pick)
        } else {
            Bar(host, node, rows, selected, pick, Modifier.align(Alignment.BottomCenter))
        }
    }
}

@Composable
private fun Bar(
    host: ControlHost,
    node: ControlNode,
    rows: List<TabRow>,
    selected: String,
    pick: (TabRow) -> Unit,
    modifier: Modifier,
) {
    val density = LocalDensity.current
    val ui = host.chromeUi
    var height by remember { mutableFloatStateOf(0f) }
    Inset(host, node, left = 0f, right = 0f, bottom = height)
    SideEffect { ui.barHeight = height }
    ShortNavigationBar(
        modifier = modifier.onSizeChanged { height = it.height / density.density },
    ) {
        for (row in rows) {
            ShortNavigationBarItem(
                selected = row.id == selected,
                onClick = { pick(row) },
                icon = { TabIcon(row) },
                label = { Text(row.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
        }
    }
}

@Composable
private fun Rail(
    host: ControlHost,
    node: ControlNode,
    rows: List<TabRow>,
    selected: String,
    large: Boolean,
    pick: (TabRow) -> Unit,
) {
    val density = LocalDensity.current
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val state = rememberWideNavigationRailState(
        if (large) WideNavigationRailValue.Expanded else WideNavigationRailValue.Collapsed,
    )
    val scope = rememberCoroutineScope()
    LaunchedEffect(large) { if (large) state.expand() else state.collapse() }
    val expanded = state.targetValue == WideNavigationRailValue.Expanded
    var width by remember { mutableFloatStateOf(0f) }
    Inset(host, node, left = if (rtl) 0f else width, right = if (rtl) width else 0f, bottom = 0f)
    SideEffect { host.chromeUi.barHeight = 0f }
    WideNavigationRail(
        state = state,
        modifier = Modifier.fillMaxHeight().onSizeChanged { width = it.width / density.density },
        header = {
            Column {
                val toggle = Symbols.vector(if (expanded) "menu_open" else "menu")
                if (toggle != null) {
                    IconButton(
                        onClick = { scope.launch { if (expanded) state.collapse() else state.expand() } },
                    ) {
                        Icon(toggle, contentDescription = if (expanded) "Collapse navigation" else "Expand navigation")
                    }
                }
                RailPrimary(host)
            }
        },
    ) {
        for (row in rows) {
            WideNavigationRailItem(
                railExpanded = expanded,
                selected = row.id == selected,
                onClick = { pick(row) },
                icon = { TabIcon(row) },
                label = { Text(row.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
        }
    }
}

/** Sends the room the bar or rail takes each time it changes. */
@Composable
private fun Inset(host: ControlHost, node: ControlNode, left: Float, right: Float, bottom: Float) {
    LaunchedEffect(node, left) { host.sendNumber(node, left.toDouble(), TabChannel.INSET_LEFT) }
    LaunchedEffect(node, right) { host.sendNumber(node, right.toDouble(), TabChannel.INSET_RIGHT) }
    LaunchedEffect(node, bottom) { host.sendNumber(node, bottom.toDouble(), TabChannel.INSET_BOTTOM) }
}

@Composable
private fun TabIcon(row: TabRow) {
    val vector = Symbols.vector(row.symbol)
    BadgedBox(
        badge = {
            if (row.badge.isNotEmpty()) Badge { Text(row.badge) }
        },
    ) {
        if (vector != null) {
            Icon(vector, contentDescription = null)
        } else {
            Box(Modifier.size(24.dp))
        }
    }
}

/** Space under the rail's menu button before the floating action button, as Material spaces it. */
@Composable
private fun RailPrimary(host: ControlHost) {
    if (host.pageChrome?.string(Prop.SYMBOL) == null) return
    Spacer(Modifier.height(8.dp))
    PrimaryButton(host, inRail = true)
}
