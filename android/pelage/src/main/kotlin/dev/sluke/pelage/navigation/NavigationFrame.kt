package dev.sluke.pelage.navigation

import android.annotation.SuppressLint
import android.content.Context
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.theme.PelageTheme

/** What the list and the page's top app bar agree on; snapshot state, main thread only. */
class NavigationUi {
    /** The window is 600 dp or wider: the list sits beside the page. */
    var wide by mutableStateOf(false)
        internal set

    /** The page is in front, or on its way there, on a phone-sized window. */
    var pushed by mutableStateOf(false)
        internal set

    /** The app hid the list: the page fills the window with no top app bar of the list's. */
    var hidden by mutableStateOf(false)
        internal set
}

/**
 * The activity's content when the app has a sidebar: the Material list behind, and the page
 * (GPUI's surface with its controls) in front of it. On a phone-sized window the page slides over
 * the list and the back gesture previews the list behind it; from 600 dp the page sits beside
 * the list. Without a sidebar the list draws nothing and the page fills the window.
 *
 * The page is moved with view properties set during the list's own layout pass, so the list and
 * GPUI's surface move in the same frame.
 */
@SuppressLint("ViewConstructor")
class NavigationFrame(
    context: Context,
    val page: View,
    host: ControlHost,
    /** The page's geometry changed in a way its insets depend on. */
    private val onPageMoved: () -> Unit,
) : FrameLayout(context) {
    /** The page's start edge in pixels while it sits beside the list, else 0. */
    var pageStart = 0
        private set

    private val list = ComposeView(context).apply {
        setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
        setContent { PelageTheme { NavigationPane(host, this@NavigationFrame) } }
    }

    init {
        addView(list, LayoutParams(MATCH_PARENT, MATCH_PARENT))
        addView(page, LayoutParams(MATCH_PARENT, MATCH_PARENT))
    }

    /** Puts the page's start edge at [start] pixels, beside the list, or back at 0. */
    internal fun placePage(start: Int) {
        if (start == pageStart) return
        pageStart = start
        val params = page.layoutParams as LayoutParams
        params.marginStart = start
        page.layoutParams = params
        onPageMoved()
    }

    /** The page's slide and its back preview, in pixels toward the end edge. */
    internal fun slidePage(translationX: Float) {
        page.translationX = translationX
    }
}
