package dev.sluke.nativegpui.menus

import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.DpOffset
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.controls.MenuItems
import dev.sluke.nativegpui.controls.MenuRow
import dev.sluke.nativegpui.controls.MenuRows

/**
 * The shared menu model as a Material menu, drawn by the same rows as pop-up buttons
 * ([MenuItems]): submenus open in place behind a back row, checks, disabled rows and key
 * equivalents (while a hardware keyboard is attached) look the same everywhere. [onPick] gets the
 * row's depth-first index; the caller closes the menu.
 */
@Composable
internal fun NativeMenu(
    entries: List<BatchMenuEntry>,
    expanded: Boolean,
    onDismiss: () -> Unit,
    onPick: (Int) -> Unit,
    offset: DpOffset = DpOffset.Zero,
) {
    val rows = remember(entries) { MenuRows.of(entries) }
    var path by remember(entries) { mutableStateOf(emptyList<MenuRow>()) }
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = {
            path = emptyList()
            onDismiss()
        },
        offset = offset,
        shape = MaterialTheme.shapes.large,
    ) {
        MenuItems(rows, -1, path, { path = it }) { index ->
            path = emptyList()
            onPick(index)
        }
    }
}
