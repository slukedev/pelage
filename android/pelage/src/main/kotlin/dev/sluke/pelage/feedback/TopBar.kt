@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.feedback

import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TopAppBarScrollBehavior
import androidx.compose.material3.TopAppBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.chrome.PageActions
import dev.sluke.pelage.chrome.wideWindow
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import java.util.WeakHashMap

/**
 * Each window's top app bar state, shared by the bar and the native lists under it: a form's
 * scrolling collapses the bar through its nested scroll connection, in the same frame.
 */
internal object TopBars {
    private val states = WeakHashMap<ControlHost, TopAppBarState>()
    private val present = WeakHashMap<ControlHost, MutableState<Boolean>>()

    fun state(host: ControlHost): TopAppBarState =
        states.getOrPut(host) { TopAppBarState(-Float.MAX_VALUE, 0f, 0f) }

    /** Snapshot state, so a list under the bar recomposes when the bar comes or goes. */
    fun shown(host: ControlHost): Boolean = presence(host).value

    fun setShown(host: ControlHost, shown: Boolean) {
        presence(host).value = shown
    }

    private fun presence(host: ControlHost) = present.getOrPut(host) { mutableStateOf(false) }

    @Composable
    fun behavior(host: ControlHost): TopAppBarScrollBehavior =
        TopAppBarDefaults.exitUntilCollapsedScrollBehavior(state = state(host))
}

/**
 * `native_root(..).title(t)`: Material 3 Expressive's large flexible top app bar, its frame
 * the status bar plus the expanded bar. A native list under it collapses it to the small bar as
 * it scrolls, and the bar takes the scrolled container colour once content passes under it;
 * GPUI's own scrolling (the `VALUE` prop, in dp) tints it without collapsing it. With tabs it
 * names the page and, on a pushed page, shows the back arrow (`ACTIVATABLE`).
 */
@Composable
internal fun TopBarControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val title = node.string(Prop.TITLE).orEmpty()
    val gpuiScrolled = node.double(Prop.VALUE, 0.0) > 0.0
    val state = TopBars.state(host)
    DisposableEffect(node) {
        TopBars.setShown(host, true)
        onDispose { TopBars.setShown(host, false) }
    }
    LaunchedEffect(gpuiScrolled) {
        if (state.heightOffset == 0f) state.contentOffset = if (gpuiScrolled) -1f else 0f
    }
    val colors = MaterialTheme.colorScheme
    Box(modifier) {
        LargeFlexibleTopAppBar(
            title = { Text(title, modifier = Modifier.semantics { heading() }) },
            navigationIcon = { BackArrow(node.bool(Prop.ACTIVATABLE, false)) },
            colors = TopAppBarDefaults.topAppBarColors(
                // GPUI's page shows through until content passes under the bar.
                containerColor = Color.Transparent,
                scrolledContainerColor = colors.surfaceContainerHigh,
            ),
            actions = { PageActions(host, wide = wideWindow()) },
            scrollBehavior = TopBars.behavior(host),
        )
    }
}

/** A pushed page's back arrow, through the activity's dispatcher so it pops as Back does. */
@Composable
private fun BackArrow(shown: Boolean) {
    val dispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher ?: return
    val icon = Symbols.vector("arrow_back") ?: return
    if (!shown) return
    IconButton(onClick = { dispatcher.onBackPressed() }) {
        Icon(icon, contentDescription = "Back")
    }
}
