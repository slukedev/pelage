@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.controls

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

/** A menu row with the depth-first index a pick reports, separators and submenu rows counted. */
internal class MenuRow(val entry: BatchMenuEntry, val index: Int, val children: List<MenuRow>)

internal object MenuRows {
    fun of(entries: List<BatchMenuEntry>): List<MenuRow> = build(entries, intArrayOf(0))

    private fun build(entries: List<BatchMenuEntry>, next: IntArray): List<MenuRow> =
        entries.map { entry ->
            val index = next[0]++
            val children = (entry as? BatchMenuEntry.Item)?.submenu?.let { build(it, next) } ?: emptyList()
            MenuRow(entry, index, children)
        }

    /** The item at depth-first `index`, or null. */
    fun find(rows: List<MenuRow>, index: Int): BatchMenuEntry.Item? {
        for (row in rows) {
            if (row.index == index) return row.entry as? BatchMenuEntry.Item
            find(row.children, index)?.let { return it }
        }
        return null
    }

    /** A key equivalent as Android shows it: Ctrl stands for Cmd. */
    fun shortcut(item: BatchMenuEntry.Item): String {
        if (item.keyEquivalent.isEmpty()) return ""
        val parts = buildList {
            if (item.keyModifiers and (1 or 8) != 0) add("Ctrl")
            if (item.keyModifiers and 2 != 0) add("Alt")
            if (item.keyModifiers and 4 != 0) add("Shift")
            add(item.keyEquivalent.uppercase())
        }
        return parts.joinToString("+")
    }
}

/**
 * Menu rows as Material menu items. A submenu opens in place with a back row first, the way
 * Android's own popup menus do, since Compose has no cascading menus. View rows are not shown
 * but keep their index. The selected row (a pop-up's) wears the selected container.
 */
@Composable
internal fun ColumnScope.MenuItems(
    rows: List<MenuRow>,
    selected: Int,
    path: List<MenuRow>,
    open: (List<MenuRow>) -> Unit,
    pick: (Int) -> Unit,
) {
    val shown = path.lastOrNull()?.children ?: rows
    val keyboard = LocalConfiguration.current.keyboard != Configuration.KEYBOARD_NOKEYS
    if (path.isNotEmpty()) {
        val parent = path.last().entry as BatchMenuEntry.Item
        DropdownMenuItem(
            text = { Text(parent.title, style = MaterialTheme.typography.titleSmall) },
            onClick = { open(path.dropLast(1)) },
            leadingIcon = { SymbolIcon("arrow_back", 24.dp) },
        )
        HorizontalDivider()
    }
    for (row in shown) {
        when (val entry = row.entry) {
            is BatchMenuEntry.Separator -> HorizontalDivider()
            is BatchMenuEntry.View -> Unit
            is BatchMenuEntry.Item -> {
                val isSelected = row.index == selected
                val leading: (@Composable () -> Unit)? = when {
                    entry.hasDot -> {
                        { Box(Modifier.size(12.dp).background(Color(entry.dotArgb), CircleShape)) }
                    }
                    entry.symbol.isNotEmpty() && Symbols.has(entry.symbol) -> {
                        { SymbolIcon(entry.symbol, 24.dp) }
                    }
                    else -> null
                }
                val trailing: (@Composable () -> Unit)? = when {
                    row.children.isNotEmpty() -> {
                        { SymbolIcon("chevron_right", 24.dp) }
                    }
                    entry.checked == Checked.ON || isSelected -> {
                        { SymbolIcon("check", 24.dp) }
                    }
                    entry.checked == Checked.MIXED -> {
                        { SymbolIcon("remove", 24.dp) }
                    }
                    keyboard && entry.keyEquivalent.isNotEmpty() -> {
                        { Text(MenuRows.shortcut(entry), style = MaterialTheme.typography.labelLarge) }
                    }
                    else -> null
                }
                DropdownMenuItem(
                    text = { Text(entry.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    onClick = { if (row.children.isNotEmpty()) open(path + row) else pick(row.index) },
                    modifier = if (isSelected) {
                        Modifier.background(MaterialTheme.colorScheme.secondaryContainer, MaterialTheme.shapes.medium)
                    } else {
                        Modifier
                    },
                    leadingIcon = leading,
                    trailingIcon = trailing,
                    enabled = entry.enabled,
                )
            }
        }
    }
}

/**
 * `native_popup`: a read-only exposed dropdown field showing the selected row (Material's
 * select field), or, pulled down, a button whose face is entry 0 and whose menu holds the rest.
 * A pick ticks, shows at once, and reports its depth-first index.
 */
@Composable
internal fun PopupControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    @Suppress("UNCHECKED_CAST")
    val entries = node.props[Prop.MENU] as? List<BatchMenuEntry> ?: emptyList()
    val rows = remember(entries) { MenuRows.of(entries) }
    val pullDown = node.bool(Prop.PULL_DOWN, false)
    val selected = node.int(Prop.SELECTED_INDEX, -1)
    val enabled = node.enabled()
    var expanded by remember { mutableStateOf(false) }
    var path by remember { mutableStateOf(emptyList<MenuRow>()) }
    val view = LocalView.current
    val close = {
        expanded = false
        path = emptyList()
    }
    val pick = { index: Int ->
        if (!pullDown) node.props[Prop.SELECTED_INDEX] = index
        Haptics.tick(view)
        close()
        host.sendMenuPick(node, index)
    }
    val label = node.label()
    Box(modifier.described(label), contentAlignment = Alignment.CenterStart) {
        if (pullDown) {
            val face = (rows.firstOrNull()?.entry as? BatchMenuEntry.Item)?.title.orEmpty()
            val menuRows = if (rows.isNotEmpty()) rows.drop(1) else rows
            Box {
                val content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
                    Text(face, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                    SymbolIcon("expand_more", ButtonDefaults.IconSize)
                }
                if (node.bool(Prop.EMPHASIZED, false) || node.int(Prop.BUTTON_KIND, ButtonKind.TEXT) == ButtonKind.TONAL) {
                    FilledTonalButton({ expanded = true }, ButtonDefaults.shapes(), enabled = enabled, content = content)
                } else {
                    TextButton({ expanded = true }, ButtonDefaults.shapes(), enabled = enabled, content = content)
                }
                DropdownMenu(expanded = expanded, onDismissRequest = close) {
                    MenuItems(menuRows, -1, path, { path = it }, pick)
                }
            }
        } else {
            val face = MenuRows.find(rows, selected)?.title.orEmpty()
            ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { if (enabled) expanded = it }) {
                OutlinedTextField(
                    value = face,
                    onValueChange = {},
                    modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled),
                    enabled = enabled,
                    readOnly = true,
                    singleLine = true,
                    textStyle = fieldTextStyle(
                        MaterialTheme.typography,
                        node.int(Prop.CONTROL_SIZE, ControlSize.REGULAR),
                        node.float(Prop.FONT_SIZE),
                    ),
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
                )
                ExposedDropdownMenu(expanded = expanded, onDismissRequest = close) {
                    MenuItems(rows, selected, path, { path = it }, pick)
                }
            }
        }
    }
}

/**
 * `native_path_control`: a text button with the leaf's name (bold when emphasized or matched)
 * and a menu of the leaf and its ancestors, each reporting its own path.
 */
@Composable
internal fun PathControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val titles = node.strings(Prop.TITLES)
    var expanded by remember { mutableStateOf(false) }
    val view = LocalView.current
    Box(modifier, contentAlignment = Alignment.CenterStart) {
        Box {
            TextButton(
                { expanded = true },
                ButtonDefaults.shapes(),
                Modifier.heightIn(min = 40.dp),
                enabled = node.enabled(),
            ) {
                SymbolIcon("folder", ButtonDefaults.IconSize)
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                Text(
                    titles.firstOrNull().orEmpty(),
                    fontWeight = if (node.bool(Prop.EMPHASIZED, false)) FontWeight.SemiBold else null,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                SymbolIcon("expand_more", ButtonDefaults.IconSize)
            }
            DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                titles.forEachIndexed { index, title ->
                    DropdownMenuItem(
                        text = { Text(title, maxLines = 1) },
                        onClick = {
                            Haptics.tick(view)
                            expanded = false
                            host.sendMenuPick(node, index)
                        },
                        leadingIcon = { SymbolIcon("folder", 24.dp) },
                    )
                }
            }
        }
    }
}

/**
 * `native_context_menu`'s menu: a zero-sized node at the long press (or click) point, its menu
 * shown at once with the long-press haptic. A pick reports its index; any dismissal reports
 * closing, after which Rust drops the node.
 */
@Composable
internal fun ContextMenuControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    @Suppress("UNCHECKED_CAST")
    val entries = node.props[Prop.MENU] as? List<BatchMenuEntry> ?: emptyList()
    val rows = remember(entries) { MenuRows.of(entries) }
    var path by remember { mutableStateOf(emptyList<MenuRow>()) }
    var open by remember { mutableStateOf(true) }
    val view = LocalView.current
    LaunchedEffect(Unit) { Haptics.longPress(view) }
    val close = {
        if (open) {
            open = false
            host.sendMenuClose(node, ContextChannel.CLOSE)
        }
    }
    Box(modifier) {
        DropdownMenu(expanded = open && node.bool(Prop.EXPANDED, false), onDismissRequest = close) {
            MenuItems(rows, -1, path, { path = it }) { index ->
                Haptics.tick(view)
                open = false
                host.sendMenuPick(node, index)
            }
        }
    }
}

/** Rust's context menu channels (`context_menu.rs`). */
internal object ContextChannel {
    const val CLOSE = 1
}
