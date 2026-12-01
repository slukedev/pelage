@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.menus

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenuGroup
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorPosition
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.KeyModifier
import dev.sluke.nativegpui.symbols.MaterialSymbols

/** A menu row with the depth-first index Rust reports picks by, separators and submenus counted. */
internal class MenuRow(val index: Int, val entry: BatchMenuEntry, val children: List<MenuRow>)

/** Numbers [entries] in preorder, as `MenuEntry` picks are counted on every platform. */
internal fun indexMenu(entries: List<BatchMenuEntry>): List<MenuRow> {
    var next = 0
    fun walk(list: List<BatchMenuEntry>): List<MenuRow> =
        list.map { entry ->
            val index = next++
            val children = if (entry is BatchMenuEntry.Item) walk(entry.submenu) else emptyList()
            MenuRow(index, entry, children)
        }
    return walk(entries)
}

/** Rows between separators, the groups an Expressive menu shows apart; view rows are not shown. */
internal fun menuGroups(rows: List<MenuRow>): List<List<MenuRow>> {
    val groups = mutableListOf<List<MenuRow>>()
    var current = mutableListOf<MenuRow>()
    for (row in rows) {
        when (row.entry) {
            is BatchMenuEntry.Separator -> {
                if (current.isNotEmpty()) groups += current
                current = mutableListOf()
            }
            is BatchMenuEntry.Item -> current += row
            BatchMenuEntry.View -> Unit
        }
    }
    if (current.isNotEmpty()) groups += current
    return groups
}

/**
 * The shared menu model as a Material 3 Expressive menu: rows grouped between separators, each
 * group its own rounded container. A submenu replaces the rows with its own and a row back, as
 * Android's own menus do (Compose has no cascading menus). Checked rows show as selected, a row
 * with a delete symbol in the error colour, and key equivalents only while a hardware keyboard
 * is attached. [onPick] gets the row's depth-first index; the caller closes the menu.
 */
@Composable
internal fun NativeMenu(
    entries: List<BatchMenuEntry>,
    expanded: Boolean,
    onDismiss: () -> Unit,
    onPick: (Int) -> Unit,
    offset: DpOffset = DpOffset.Zero,
) {
    val rows = remember(entries) { indexMenu(entries) }
    var path by remember(entries) { mutableStateOf(listOf<MenuRow>()) }
    val level = path.lastOrNull()?.children ?: rows
    val keyboard = LocalConfiguration.current.keyboard != Configuration.KEYBOARD_NOKEYS
    val position = MenuDefaults.rememberDropdownMenuPopupPositionProvider(MenuAnchorPosition.Below, offset)
    DropdownMenuPopup(
        expanded = expanded,
        onDismissRequest = {
            path = emptyList()
            onDismiss()
        },
        popupPositionProvider = position,
    ) {
        val parent = path.lastOrNull()
        val groups = menuGroups(level)
        val count = groups.size + if (parent != null) 1 else 0
        if (parent != null) {
            DropdownMenuGroup(shapes = MenuDefaults.groupShape(0, count)) {
                DropdownMenuItem(
                    onClick = { path = path.dropLast(1) },
                    text = { Text((parent.entry as BatchMenuEntry.Item).title) },
                    shape = MenuDefaults.itemShape(0, 1).shape,
                    leadingIcon = symbol("arrow_back"),
                )
            }
            Spacer(Modifier.height(MenuDefaults.GroupSpacing))
        }
        groups.forEachIndexed { at, group ->
            val groupIndex = at + if (parent != null) 1 else 0
            DropdownMenuGroup(shapes = MenuDefaults.groupShape(groupIndex, count)) {
                group.forEachIndexed { position, row ->
                    MenuItem(row, MenuDefaults.itemShape(position, group.size).shape, keyboard) {
                        if (row.children.isNotEmpty()) {
                            path = path + row
                        } else {
                            path = emptyList()
                            onPick(row.index)
                        }
                    }
                }
            }
            if (at < groups.lastIndex) Spacer(Modifier.height(MenuDefaults.GroupSpacing))
        }
    }
}

@Composable
private fun MenuItem(
    row: MenuRow,
    shape: androidx.compose.ui.graphics.Shape,
    keyboard: Boolean,
    onClick: () -> Unit,
) {
    val item = row.entry as BatchMenuEntry.Item
    val destructive = item.symbol == "delete"
    val colors = if (destructive) {
        MenuDefaults.itemColors(
            textColor = MaterialTheme.colorScheme.error,
            leadingIconColor = MaterialTheme.colorScheme.error,
        )
    } else {
        MenuDefaults.itemColors()
    }
    val leading: (@Composable () -> Unit)? = when {
        item.checked == 1 -> symbol("check")
        item.checked == 2 -> symbol("remove")
        item.hasDot -> {
            { Box(Modifier.size(12.dp).background(Color(item.dotArgb), CircleShape)) }
        }
        item.symbol.isNotEmpty() -> symbol(item.symbol)
        else -> null
    }
    val trailing: (@Composable () -> Unit)? = when {
        row.children.isNotEmpty() -> symbol("chevron_right")
        keyboard && item.keyEquivalent.isNotEmpty() -> {
            { Text(shortcutLabel(item.keyEquivalent, item.keyModifiers), style = MaterialTheme.typography.labelLarge) }
        }
        else -> null
    }
    DropdownMenuItem(
        onClick = onClick,
        text = { Text(item.title) },
        shape = shape,
        leadingIcon = leading,
        trailingContent = trailing,
        enabled = item.enabled,
        colors = colors,
    )
}

private fun symbol(name: String): (@Composable () -> Unit)? {
    val vector = MaterialSymbols[name] ?: return null
    return { Icon(vector, contentDescription = null) }
}

/** How Android labels a chord: Ctrl stands for the Mac's Command. */
internal fun shortcutLabel(key: String, modifiers: Int): String = buildString {
    if (modifiers and (KeyModifier.CONTROL or KeyModifier.PLATFORM) != 0) append("Ctrl+")
    if (modifiers and KeyModifier.ALT != 0) append("Alt+")
    if (modifiers and KeyModifier.SHIFT != 0) append("Shift+")
    append(if (key.length == 1) key.uppercase() else key.replaceFirstChar { it.uppercase() })
}
