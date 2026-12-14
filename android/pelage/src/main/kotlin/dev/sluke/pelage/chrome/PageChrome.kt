@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalMaterial3Api::class)

package dev.sluke.pelage.chrome

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.FloatingActionButtonMenu
import androidx.compose.material3.FloatingActionButtonMenuItem
import androidx.compose.material3.FloatingToolbarDefaults
import androidx.compose.material3.HorizontalFloatingToolbar
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleFloatingActionButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.controls.Haptics
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode

/** Whether the window is 600 dp or wider, where search docks beside the title. */
@Composable
internal fun wideWindow(): Boolean {
    val window = LocalWindowInfo.current.containerSize
    return with(LocalDensity.current) { window.width.toDp() } >= 600.dp
}

/** Material's margin between a floating action button or floating toolbar and the edges. */
private val EDGE = 16.dp

@Suppress("UNCHECKED_CAST")
private fun ControlNode.strings(prop: Int): List<String> = props[prop] as? List<String> ?: emptyList()

/**
 * The page's actions in a top app bar's actions slot: search first, then as many icon buttons
 * as fit beside the title, the rest under More options.
 */
@Composable
internal fun RowScope.PageActions(host: ControlHost, wide: Boolean) {
    val node = host.pageChrome ?: return
    val actions = remember(node.strings(Prop.ACTIONS)) { ChromeModel.actions(node.strings(Prop.ACTIONS)) }
    if (node.string(Prop.PLACEHOLDER) != null) SearchAction(host, node, wide)
    val room = if (wide) ChromeModel.WIDE_ROOM else ChromeModel.COMPACT_ROOM
    val (rows, buttons) = actions.partition { it.overflow }
    val overflow = rows.isNotEmpty()
    val shown = ChromeModel.shown(buttons.size + if (overflow) 1 else 0, room).coerceAtMost(buttons.size)
    for (action in buttons.take(shown)) {
        ActionButton(action) { host.sendText(node, action.id, ChromeChannel.ACTION) }
    }
    val rest = buttons.drop(shown) + rows
    if (rest.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    Box {
        ActionButton(ChromeAction("", "More options", "more_vert", true)) { open = true }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (action in rest) {
                DropdownMenuItem(
                    text = { Text(action.title) },
                    enabled = action.enabled,
                    leadingIcon = Symbols.vector(action.symbol)?.let { icon -> { Icon(icon, contentDescription = null) } },
                    onClick = {
                        open = false
                        host.sendText(node, action.id, ChromeChannel.ACTION)
                    },
                )
            }
        }
    }
}

/** An icon button with its title as a tooltip on long press, or the title itself without a symbol. */
@Composable
private fun ActionButton(action: ChromeAction, onClick: () -> Unit) {
    val icon = Symbols.vector(action.symbol)
    TooltipBox(
        positionProvider = TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        tooltip = { PlainTooltip { Text(action.title) } },
        state = rememberTooltipState(),
    ) {
        if (icon != null) {
            IconButton(onClick = onClick, enabled = action.enabled) {
                Icon(icon, contentDescription = action.title)
            }
        } else {
            androidx.compose.material3.TextButton(onClick = onClick, enabled = action.enabled) {
                Text(action.title)
            }
        }
    }
}

/**
 * The page's floating action button, or FAB menu, at the bottom end above the navigation bar,
 * and its floating toolbar at the bottom center. On a window with a navigation rail the button
 * sits in the rail's header instead. The button hides while content scrolls down.
 */
@Composable
internal fun PageChromeLayer(host: ControlHost) {
    val node = host.pageChrome ?: return
    val ui = host.chromeUi
    val toolbar = remember(node.strings(Prop.TOOLBAR)) { ChromeModel.actions(node.strings(Prop.TOOLBAR)) }
    val hasPrimary = node.string(Prop.SYMBOL) != null
    val menu = node.strings(Prop.ITEMS).isNotEmpty()
    val bottom = if (ui.barHeight > 0f) {
        ui.barHeight.dp
    } else {
        WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    }
    Box(Modifier.fillMaxSize().padding(bottom = bottom).outsideSheet(host)) {
        if (toolbar.isNotEmpty()) {
            val inToolbar = hasPrimary && !menu && !ui.rail
            Toolbar(host, node, toolbar, inToolbar, Modifier.align(Alignment.BottomCenter).padding(bottom = EDGE))
        }
        val alone = hasPrimary && !ui.rail && (toolbar.isEmpty() || menu)
        if (alone) {
            AnimatedVisibility(
                visible = node.bool(Prop.SHOWN, true),
                modifier = Modifier.align(Alignment.BottomEnd).padding(end = EDGE, bottom = EDGE),
                enter = fadeIn(MaterialTheme.motionScheme.defaultEffectsSpec()) +
                    scaleIn(MaterialTheme.motionScheme.fastSpatialSpec()),
                exit = fadeOut(MaterialTheme.motionScheme.fastEffectsSpec()) +
                    scaleOut(MaterialTheme.motionScheme.fastEffectsSpec()),
            ) {
                PrimaryButton(host, inRail = false)
            }
        }
    }
}

/** The floating action button, or a toggle that opens the FAB menu when the action has items. */
@Composable
internal fun PrimaryButton(host: ControlHost, inRail: Boolean) {
    val node = host.pageChrome ?: return
    val icon = Symbols.vector(node.string(Prop.SYMBOL).orEmpty()) ?: return
    val title = node.string(Prop.TITLE).orEmpty()
    val items = remember(node.strings(Prop.ITEMS)) { ChromeModel.actions(node.strings(Prop.ITEMS)) }
    if (items.isEmpty()) {
        FloatingActionButton(
            onClick = { if (!sheetCovers(host)) host.sendTap(node, ChromeChannel.PRIMARY) },
            modifier = Modifier.semantics { contentDescription = title },
            elevation = if (inRail) {
                androidx.compose.material3.FloatingActionButtonDefaults.loweredElevation()
            } else {
                androidx.compose.material3.FloatingActionButtonDefaults.elevation()
            },
        ) {
            Icon(icon, contentDescription = null)
        }
        return
    }
    FabMenu(host, node, icon, title, items, if (inRail) Alignment.Start else Alignment.End)
}

@Composable
private fun FabMenu(
    host: ControlHost,
    node: ControlNode,
    icon: ImageVector,
    title: String,
    items: List<ChromeAction>,
    align: Alignment.Horizontal,
) {
    val view = LocalView.current
    var expanded by rememberSaveable { mutableStateOf(false) }
    BackHandler(expanded) { expanded = false }
    val close = Symbols.vector("close")
    FloatingActionButtonMenu(
        expanded = expanded,
        horizontalAlignment = align,
        button = {
            ToggleFloatingActionButton(
                checked = expanded,
                onCheckedChange = {
                    expanded = it
                    Haptics.toggle(view, it)
                },
                modifier = Modifier.semantics {
                    contentDescription = title
                    stateDescription = if (expanded) "Expanded" else "Collapsed"
                },
            ) {
                val shown = if (checkedProgress > 0.5f && close != null) close else icon
                Icon(shown, contentDescription = null)
            }
        },
    ) {
        for (item in items) {
            FloatingActionButtonMenuItem(
                onClick = {
                    expanded = false
                    host.sendText(node, item.id, ChromeChannel.PRIMARY_ITEM)
                },
                text = { Text(item.title) },
                icon = { Symbols.vector(item.symbol)?.let { Icon(it, contentDescription = null) } },
            )
        }
    }
}

/** Material 3 Expressive's horizontal floating toolbar, holding the primary action when given. */
@Composable
private fun Toolbar(
    host: ControlHost,
    node: ControlNode,
    actions: List<ChromeAction>,
    withPrimary: Boolean,
    modifier: Modifier,
) {
    val content: @Composable RowScope.() -> Unit = {
        for (action in actions) {
            ActionButton(action) { host.sendText(node, action.id, ChromeChannel.TOOLBAR) }
        }
    }
    val primary = Symbols.vector(node.string(Prop.SYMBOL).orEmpty())
    if (withPrimary && primary != null) {
        HorizontalFloatingToolbar(
            expanded = true,
            modifier = modifier,
            colors = FloatingToolbarDefaults.vibrantFloatingToolbarColors(),
            floatingActionButton = {
                FloatingToolbarDefaults.VibrantFloatingActionButton(
                    onClick = { host.sendTap(node, ChromeChannel.PRIMARY) },
                ) {
                    Icon(primary, contentDescription = node.string(Prop.TITLE))
                }
            },
            content = content,
        )
    } else {
        HorizontalFloatingToolbar(expanded = true, modifier = modifier, content = content)
    }
}
