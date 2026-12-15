@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalMaterial3Api::class)

package dev.sluke.pelage.navigation

import android.view.HapticFeedbackConstants
import androidx.activity.BackEventCompat
import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.BatchMenuEntry
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import dev.sluke.pelage.menus.NativeMenu
import dev.sluke.pelage.controls.Symbols
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.launch

/** Event channels on the navigation node, as `sidebar.rs` numbers them. */
internal object NavChannel {
    const val SELECT = 0
    const val EXPAND = 1
    const val COLLAPSE = 2
    const val MENU_ASK = 3
    const val MENU_PICK = 4
    const val CONTENT_BACK = 6
}

/** Material's list-detail breakpoint: from here the list sits beside the page. */
private val WIDE = 600.dp

/** How far the list drifts toward the start while a page covers it, as a fraction of the width. */
private const val PARALLAX = 0.25f

/**
 * How far the back preview slides the page toward the swipe, as a fraction of the width. The page
 * slides rather than shrinks: a SurfaceView's buffer does not follow its parent's scale, and the
 * page's controls must stay on GPUI's pixels.
 */
private const val PREVIEW_SHIFT = 0.3f

@Composable
internal fun NavigationPane(host: ControlHost, frame: NavigationFrame) {
    val node = host.navigation
    if (node == null) {
        SideEffect {
            frame.placePage(0)
            frame.slidePage(0f)
        }
        return
    }
    val hidden = node.int(Prop.STYLE, 0) == 1
    val ui = host.navigationUi
    if (hidden) {
        // A first-run welcome: the page fills the window with no list, bar or back of the list's.
        SideEffect {
            ui.hidden = true
            ui.pushed = false
            frame.placePage(0)
            frame.slidePage(0f)
        }
        return
    }
    // While the app has pages of its own pushed, Back pops those first, on any width.
    BackHandler(enabled = node.bool(Prop.ON, false)) {
        host.sendText(node, "", NavChannel.CONTENT_BACK)
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= WIDE
        SideEffect {
            ui.wide = wide
            ui.hidden = false
        }
        @Suppress("UNCHECKED_CAST")
        val items = node.props[Prop.ITEMS] as? List<String> ?: emptyList()
        val rows = remember(items) { parseRows(items) }
        val selected = node.string(Prop.TEXT).orEmpty()
        if (wide) {
            val listShown = node.bool(Prop.EXPANDED, true)
            val paneWidth = ((node.props[Prop.WIDTH] as? Float) ?: 360f).dp
            val paneWidthPx = with(LocalDensity.current) { paneWidth.roundToPx() }
            SideEffect {
                ui.pushed = false
                frame.placePage(if (listShown) paneWidthPx else 0)
                frame.slidePage(0f)
            }
            if (listShown) {
                Box(Modifier.width(paneWidth).fillMaxHeight()) {
                    ListScreen(node, host, rows, selected, wide = true)
                }
            }
        } else {
            Compact(node, host, frame, rows, selected, maxWidth.value)
        }
    }
}

/**
 * The phone-sized layout: the list, and the page sliding over it. The app's selection drives the
 * push and pop; the back gesture previews the list and pops at once, and Rust is told.
 */
@Composable
private fun Compact(
    node: ControlNode,
    host: ControlHost,
    frame: NavigationFrame,
    rows: List<NavRow>,
    selected: String,
    widthDp: Float,
) {
    val ui = host.navigationUi
    // A pop the person made shows at once; the app's answer catches up a frame later.
    var poppedFor by remember { mutableStateOf<String?>(null) }
    val pushed = node.bool(Prop.SHOWN, selected.isNotEmpty()) && poppedFor != selected
    val progress = remember { Animatable(if (pushed) 1f else 0f) }
    val preview = remember { Animatable(0f) }
    var edge by remember { mutableIntStateOf(BackEventCompat.EDGE_LEFT) }
    val spatial = MaterialTheme.motionScheme.defaultSpatialSpec<Float>()
    val effects = MaterialTheme.motionScheme.fastEffectsSpec<Float>()
    val scope = rememberCoroutineScope()
    SideEffect {
        ui.pushed = pushed
        frame.placePage(0)
    }
    LaunchedEffect(selected) { if (selected != poppedFor) poppedFor = null }
    LaunchedEffect(pushed) { progress.animateTo(if (pushed) 1f else 0f, spatial) }
    PredictiveBackHandler(enabled = pushed && !node.bool(Prop.ON, false)) { events ->
        try {
            events.collect { event ->
                edge = event.swipeEdge
                preview.snapTo(event.progress)
            }
            poppedFor = selected
            host.sendText(node, "", NavChannel.SELECT)
            scope.launch { preview.animateTo(0f, effects) }
        } catch (cancelled: CancellationException) {
            scope.launch { preview.animateTo(0f, spatial) }
            throw cancelled
        }
    }
    val density = LocalDensity.current
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    Box(
        Modifier
            .fillMaxSize()
            .layout { measurable, constraints ->
                val placeable = measurable.measure(constraints)
                layout(placeable.width, placeable.height) {
                    // Read here, in placement: a moving page re-places without recomposing.
                    val width = placeable.width.toFloat()
                    val shown = progress.value.coerceIn(0f, 1f)
                    val back = preview.value
                    val shift = PREVIEW_SHIFT * width * back *
                        if (edge == BackEventCompat.EDGE_LEFT) 1f else -1f
                    val away = (1f - shown) * width * if (rtl) -1f else 1f
                    frame.slidePage(away + shift)
                    placeable.place(0, 0)
                }
            },
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .graphicsLayer {
                    val drift = -PARALLAX * widthDp * density.density * progress.value * (1f - preview.value)
                    translationX = if (rtl) -drift else drift
                },
        ) {
            ListScreen(node, host, rows, selected = "", wide = false)
        }
    }
}

/** The list: a large flexible top app bar over Material's segmented list rows. */
@Composable
private fun ListScreen(
    node: ControlNode,
    host: ControlHost,
    rows: List<NavRow>,
    selected: String,
    wide: Boolean,
) {
    val title = node.string(Prop.TITLE).orEmpty().ifEmpty { appLabel() }
    val behavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    val visible = remember(rows, wide) { sections(visibleRows(rows, wide)) }
    val colors = MaterialTheme.colorScheme
    Column(
        Modifier
            .fillMaxSize()
            .background(colors.surfaceContainer)
            .nestedScroll(behavior.nestedScrollConnection),
    ) {
        LargeFlexibleTopAppBar(
            title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            colors = TopAppBarDefaults.topAppBarColors(
                containerColor = colors.surfaceContainer,
                scrolledContainerColor = colors.surfaceContainer,
            ),
            windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Start),
            scrollBehavior = behavior,
        )
        val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        LazyColumn(
            Modifier.fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = bottom + 16.dp),
        ) {
            for (section in visible) {
                when (section) {
                    is NavSection.Header -> header(section.row, node, host, wide)
                    is NavSection.Items -> rows(section, node, host, selected, wide)
                }
            }
        }
    }
}

private fun LazyListScope.header(row: NavRow, node: ControlNode, host: ControlHost, wide: Boolean) {
    item(key = row.id, contentType = "header") {
        val expandable = wide && row.hasChildren
        Box(
            Modifier
                .fillMaxWidth()
                .padding(start = 16.dp, end = 4.dp, top = 20.dp, bottom = 8.dp),
        ) {
            Text(
                row.title,
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .align(androidx.compose.ui.Alignment.CenterStart)
                    .semantics { heading() },
            )
            if (expandable) {
                IconButton(
                    onClick = { toggle(row, node, host) },
                    modifier = Modifier.align(androidx.compose.ui.Alignment.CenterEnd),
                ) {
                    ExpandIcon(row.isExpanded)
                }
            }
        }
    }
}

private fun LazyListScope.rows(
    section: NavSection.Items,
    node: ControlNode,
    host: ControlHost,
    selected: String,
    wide: Boolean,
) {
    val count = section.rows.size
    section.rows.forEachIndexed { index, row ->
        item(key = row.id, contentType = "row") {
            Column {
                NavItem(row, node, host, row.id == selected && wide, index, count, row.depth - section.base)
                if (index < count - 1) Spacer(Modifier.height(ListItemDefaults.SegmentedGap))
            }
        }
    }
}

@Composable
private fun NavItem(
    row: NavRow,
    node: ControlNode,
    host: ControlHost,
    selected: Boolean,
    index: Int,
    count: Int,
    indent: Int,
) {
    val view = LocalView.current
    val colors = MaterialTheme.colorScheme
    val menus = node.bool(Prop.ACTIVATABLE, false)
    var asked by remember { mutableStateOf(false) }
    var shownSerial by remember { mutableLongStateOf(0L) }
    val serial = (node.props[Prop.OPEN_SERIAL] as? Long) ?: 0L
    val menuRow = node.string(Prop.SUBTITLE)
    LaunchedEffect(serial, menuRow) {
        if (asked && menuRow == row.id && serial != shownSerial) shownSerial = serial
    }
    val menuOpen = asked && menuRow == row.id && shownSerial == serial && serial != 0L
    Box {
        SegmentedListItem(
            selected = selected,
            onClick = { host.sendText(node, row.id, NavChannel.SELECT) },
            shapes = ListItemDefaults.segmentedShapes(index, count),
            leadingContent = Symbols.vector(row.symbol)?.let { vector ->
                { Icon(vector, contentDescription = null) }
            },
            trailingContent = trailing(row, node, host),
            onLongClick = if (menus) {
                {
                    view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                    asked = true
                    host.sendText(node, row.id, NavChannel.MENU_ASK)
                }
            } else {
                null
            },
            contentPadding = PaddingValues(
                start = 16.dp + 24.dp * indent.coerceAtLeast(0),
                end = 16.dp,
                top = 8.dp,
                bottom = 8.dp,
            ),
            modifier = Modifier.semantics {
                if (row.hasChildren) stateDescription = if (row.isExpanded) "Expanded" else "Collapsed"
            },
        ) {
            Text(
                row.title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = if (row.isMuted && !selected) colors.onSurfaceVariant else androidx.compose.ui.graphics.Color.Unspecified,
            )
        }
        if (asked) {
            @Suppress("UNCHECKED_CAST")
            val entries = node.props[Prop.MENU] as? List<BatchMenuEntry> ?: emptyList()
            NativeMenu(
                entries = entries,
                expanded = menuOpen,
                onDismiss = { asked = false },
                onPick = { index ->
                    asked = false
                    host.sendMenuPick(node, index, NavChannel.MENU_PICK)
                },
            )
        }
    }
}

private fun trailing(row: NavRow, node: ControlNode, host: ControlHost): (@Composable () -> Unit)? {
    if (!row.hasChildren && row.badge.isEmpty()) return null
    return {
        androidx.compose.foundation.layout.Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
            if (row.badge.isNotEmpty()) {
                Text(
                    row.badge,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (row.hasChildren) {
                IconButton(onClick = { toggle(row, node, host) }) { ExpandIcon(row.isExpanded) }
            }
        }
    }
}

@Composable
private fun ExpandIcon(expanded: Boolean) {
    val vector = Symbols.vector(if (expanded) "expand_less" else "expand_more") ?: return
    Icon(vector, contentDescription = if (expanded) "Collapse" else "Expand")
}

private fun toggle(row: NavRow, node: ControlNode, host: ControlHost) {
    host.sendText(node, row.id, if (row.isExpanded) NavChannel.COLLAPSE else NavChannel.EXPAND)
}

@Composable
private fun appLabel(): String {
    val context = LocalContext.current
    return remember(context) { context.applicationInfo.loadLabel(context.packageManager).toString() }
}
