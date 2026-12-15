@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.navigation

import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TopAppBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.chrome.PageActions
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost

/**
 * The page's title: Material 3 Expressive's large flexible top app bar with the selected row's
 * title and, on a phone-sized window, the back arrow. Pages do not repeat the title. GPUI's
 * page starts below the expanded bar; as it scrolls (the `VALUE` prop, in dp) the bar collapses
 * by as much, down to the small bar, and takes the scrolled colour once content passes under
 * it. It is transparent over the page until then, and moves with the page because it lives in
 * the page's control layer. Back goes through the activity's dispatcher, so the arrow and the
 * gesture pop the same way.
 */
@Composable
internal fun NavigationPageBar(host: ControlHost) {
    val node = host.navigation ?: return
    val ui = host.navigationUi
    if (ui.hidden) return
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
    val scrolled = with(LocalDensity.current) { node.double(Prop.VALUE, 0.0).toFloat() * density }
    val state = remember { TopAppBarState(-Float.MAX_VALUE, 0f, 0f) }
    // GPUI scrolls, not a nested scroll connection, so the offsets follow its scroll directly;
    // the state clamps the height offset to the bar's collapsible range.
    SideEffect {
        state.heightOffset = -scrolled
        state.contentOffset = -scrolled
    }
    val dispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    LargeFlexibleTopAppBar(
        title = {
            Text(
                title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.semantics { heading() },
            )
        },
        navigationIcon = {
            val back = Symbols.vector("arrow_back")
            if (!ui.wide && back != null && dispatcher != null) {
                IconButton(onClick = { dispatcher.onBackPressed() }) {
                    Icon(back, contentDescription = "Back")
                }
            }
        },
        actions = { PageActions(host, wide = ui.wide) },
        windowInsets = WindowInsets.statusBars,
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = Color.Transparent,
            scrolledContainerColor = MaterialTheme.colorScheme.surfaceContainer,
        ),
        scrollBehavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior(state = state),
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
