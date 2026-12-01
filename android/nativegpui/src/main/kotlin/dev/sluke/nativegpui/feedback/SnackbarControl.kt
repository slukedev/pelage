package dev.sluke.nativegpui.feedback

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDefaults
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode

private const val ACTION = 1
private const val CLOSE = 2

/** Material's snackbar enters from 80% scale while fading in. */
private const val ENTER_SCALE = 0.8f

/**
 * `show_toast`: Material's `Snackbar` at the frame GPUI laid out, bottom centred above the
 * navigation bar and the keyboard. It enters with the motion scheme's springs and fades out
 * when Rust marks it leaving; the shared queue keeps the node until that exit has run. A swipe
 * to either side dismisses it.
 */
@Composable
internal fun SnackbarControl(node: ControlNode, host: ControlHost, modifier: Modifier) {
    val title = node.string(Prop.TITLE).orEmpty()
    val action = node.string(Prop.TEXT)
    val closable = node.bool(Prop.ACTIVATABLE, false)
    val leaving = node.bool(Prop.LEAVING, false)
    val motion = MaterialTheme.motionScheme
    val visible = remember(node) { MutableTransitionState(false) }
    visible.targetState = !leaving
    var closed by remember(node) { mutableStateOf(false) }

    fun report(channel: Int) {
        if (closed) return
        closed = true
        host.sendTap(node, channel)
    }

    val swipe = rememberSwipeToDismissBoxState()
    Box(modifier, contentAlignment = Alignment.BottomCenter) {
        AnimatedVisibility(
            visibleState = visible,
            enter = fadeIn(motion.defaultEffectsSpec()) +
                scaleIn(motion.fastSpatialSpec(), initialScale = ENTER_SCALE),
            exit = fadeOut(motion.fastEffectsSpec()) +
                scaleOut(motion.fastEffectsSpec(), targetScale = ENTER_SCALE),
        ) {
            SwipeToDismissBox(
                state = swipe,
                backgroundContent = {},
                onDismiss = { report(CLOSE) },
                gesturesEnabled = !leaving,
            ) {
                Snackbar(
                    // No fillMaxWidth: the snackbar spans its 600 dp cap or the frame by itself, and a
                    // minimum width would stretch its action button over the text.
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    action = action?.let { label ->
                        {
                            TextButton(
                                onClick = { report(ACTION) },
                                colors = ButtonDefaults.textButtonColors(
                                    contentColor = SnackbarDefaults.actionColor,
                                ),
                            ) { Text(label) }
                        }
                    },
                    dismissAction = if (closable) {
                        {
                            IconButton(onClick = { report(CLOSE) }) {
                                Icon(FeedbackIcons.Close, contentDescription = "Dismiss")
                            }
                        }
                    } else {
                        null
                    },
                ) { Text(title) }
            }
        }
    }
}
