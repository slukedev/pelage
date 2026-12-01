package dev.sluke.nativegpui.navigation

import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.symbols.MaterialSymbols

/**
 * The page's top app bar: the selected row's title and, on a phone-sized window, the back arrow.
 * It is transparent over GPUI's page, whose content starts below it, and it moves with the page
 * because it lives in the page's control layer. Back goes through the activity's dispatcher, so
 * the arrow and the gesture pop the same way.
 */
@Composable
internal fun NavigationPageBar(host: ControlHost) {
    val node = host.navigation ?: return
    val ui = host.navigationUi
    val selected = node.string(Prop.TEXT).orEmpty()
    // The title stays while the page slides away after a pop.
    var title by remember { mutableStateOf("") }
    if (selected.isNotEmpty()) {
        @Suppress("UNCHECKED_CAST")
        val items = node.props[Prop.ITEMS] as? List<String> ?: emptyList()
        title = rowTitle(items, selected) ?: title
    } else if (ui.wide) {
        return
    }
    val dispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    TopAppBar(
        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = {
            val back = MaterialSymbols["arrow_back"]
            if (!ui.wide && back != null && dispatcher != null) {
                IconButton(onClick = { dispatcher.onBackPressed() }) {
                    Icon(back, contentDescription = "Back")
                }
            }
        },
        windowInsets = WindowInsets.statusBars,
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = Color.Transparent,
            scrolledContainerColor = Color.Transparent,
        ),
    )
}

private fun rowTitle(items: List<String>, id: String): String? {
    var at = 0
    while (at + NavRow.STRIDE <= items.size) {
        if (items[at] == id) return items[at + 1]
        at += NavRow.STRIDE
    }
    return null
}
