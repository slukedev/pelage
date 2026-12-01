package dev.sluke.nativegpui.host

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.AbstractComposeView

/**
 * The one composition that will draw every hosted Material control over GPUI's surface. Empty
 * for now: with no pointer input inside it, every touch falls through to the surface view.
 */
class ControlLayer(context: Context) : AbstractComposeView(context) {
    init {
        isFocusable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    @Composable
    override fun Content() {
    }
}
