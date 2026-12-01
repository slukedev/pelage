@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalLayoutApi::class)

package dev.sluke.nativegpui.feedback

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlNode
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.launch

/** How far a dialog shrinks under a back gesture before it commits, as Material's dialogs do. */
private const val BACK_SCALE = 0.1f

/**
 * `present_alert`: Material's `AlertDialog` in its own window, which takes TalkBack's focus
 * when it opens. Buttons arrive in Material's order (dismissive left of confirming) and are
 * right aligned, stacking when they do not fit; a destructive one is drawn in the error colour.
 * A tap reports the button's display index on channel 0. Back, with its predictive shrink, and
 * a tap outside (only when there is a cancel button) report a cancel on channel 1. Each
 * dialog answers once.
 */
@Composable
internal fun AlertControl(node: ControlNode, host: ControlHost) {
    val title = node.string(Prop.TITLE).orEmpty()
    val message = node.string(Prop.DESCRIPTION)
    @Suppress("UNCHECKED_CAST")
    val labels = node.props[Prop.ITEMS] as? List<String> ?: emptyList()
    @Suppress("UNCHECKED_CAST")
    val roles = node.props[Prop.BUTTON_ROLES] as? List<String> ?: emptyList()
    val cancel = node.int(Prop.CANCEL_INDEX, -1)
    val style = node.int(Prop.STYLE, 0)
    var answered by remember(node) { mutableStateOf(false) }
    val scale = remember(node) { Animatable(1f) }
    val settle = MaterialTheme.motionScheme.fastSpatialSpec<Float>()
    val scope = rememberCoroutineScope()

    fun choose(index: Int) {
        if (answered) return
        answered = true
        host.sendInt(node, index.toLong())
    }

    fun dismiss() {
        if (answered) return
        answered = true
        host.sendCancel(node, DISMISS)
    }

    AlertDialog(
        onDismissRequest = ::dismiss,
        confirmButton = {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                labels.forEachIndexed { index, label ->
                    val destructive = roles.getOrNull(index) == "destructive"
                    TextButton(
                        onClick = { choose(index) },
                        shapes = ButtonDefaults.shapes(),
                        enabled = !answered,
                        colors = if (destructive) {
                            ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)
                        } else {
                            ButtonDefaults.textButtonColors()
                        },
                    ) { Text(label) }
                }
            }
        },
        modifier = Modifier
            .graphicsLayer {
                scaleX = scale.value
                scaleY = scale.value
                transformOrigin = TransformOrigin.Center
            }
            .semantics { paneTitle = title },
        icon = if (style > 0) {
            {
                Icon(
                    FeedbackIcons.Warning,
                    contentDescription = null,
                    tint = if (style == 2) MaterialTheme.colorScheme.error else Color.Unspecified,
                )
            }
        } else {
            null
        },
        title = {
            PredictiveBackHandler(enabled = !answered) { progress ->
                try {
                    progress.collect { event -> scale.snapTo(1f - BACK_SCALE * event.progress) }
                    dismiss()
                } catch (cancelled: CancellationException) {
                    scope.launch { scale.animateTo(1f, settle) }
                    throw cancelled
                }
            }
            Text(title)
        },
        text = message?.let { { Text(it) } },
        properties = DialogProperties(dismissOnClickOutside = cancel >= 0),
    )
}

private const val DISMISS = 1
