package dev.sluke.pelage.feedback

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.controls.Haptics
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import kotlinx.coroutines.launch

/** The channel a row's swipe actions report on, as `form.rs` numbers it. */
private const val SWIPE = 4

internal data class SwipeRowAction(
    val leading: Boolean,
    val title: String,
    val symbol: String,
    /** `destructive`, an ARGB colour in decimal, or empty. */
    val tone: String,
)

internal object SwipeModel {
    private const val STRIDE = 4

    fun actions(fields: List<String>): List<SwipeRowAction> = fields.chunked(STRIDE)
        .filter { it.size == STRIDE }
        .map { SwipeRowAction(it[0] == "leading", it[1], it[2], it[3]) }
}

/**
 * A form row with swipe actions: Material's `SwipeToDismissBox`, which never removes the row. A
 * swipe past the threshold ticks and, let go, springs back and opens the side's actions as a
 * menu at that edge, so a full swipe never runs one; the person taps it. TalkBack lists every
 * action on the row.
 */
@Composable
internal fun SwipeRow(row: ControlNode, host: ControlHost, shape: Shape, enabled: Boolean, content: @Composable () -> Unit) {
    @Suppress("UNCHECKED_CAST")
    val fields = row.props[Prop.SWIPES] as? List<String> ?: emptyList()
    val actions = remember(fields) { SwipeModel.actions(fields) }
    if (actions.isEmpty()) {
        content()
        return
    }
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val state = rememberSwipeToDismissBoxState()
    // The side whose actions are offered: true for leading.
    var offered by remember { mutableStateOf<Boolean?>(null) }
    val run: (Int) -> Unit = { index ->
        Haptics.confirm(view)
        host.sendInt(row, index.toLong(), SWIPE)
    }
    val armed = state.targetValue != SwipeToDismissBoxValue.Settled
    LaunchedEffect(armed) { if (armed) Haptics.threshold(view) }
    Box {
        SwipeToDismissBox(
            state = state,
            modifier = Modifier.semantics {
                customActions = actions.mapIndexed { index, action ->
                    CustomAccessibilityAction(action.title) {
                        run(index)
                        true
                    }
                }
            },
            enableDismissFromStartToEnd = actions.any { it.leading },
            enableDismissFromEndToStart = actions.any { !it.leading },
            gesturesEnabled = enabled,
            onDismiss = { value ->
                offered = value == SwipeToDismissBoxValue.StartToEnd
                scope.launch { state.reset() }
            },
            backgroundContent = {
                val leading = state.dismissDirection == SwipeToDismissBoxValue.StartToEnd
                val first = actions.firstOrNull { it.leading == leading }
                if (first != null) Background(first, leading, shape)
            },
        ) {
            content()
        }
        val side = offered
        Box(Modifier.align(if (side == true) Alignment.BottomStart else Alignment.BottomEnd)) {
            DropdownMenu(expanded = side != null, onDismissRequest = { offered = null }) {
                actions.forEachIndexed { index, action ->
                    if (action.leading != side) return@forEachIndexed
                    val destructive = action.tone == "destructive"
                    DropdownMenuItem(
                        text = {
                            Text(action.title, color = if (destructive) MaterialTheme.colorScheme.error else Color.Unspecified)
                        },
                        leadingIcon = Symbols.vector(action.symbol)?.let { icon -> { Icon(icon, contentDescription = null) } },
                        onClick = {
                            offered = null
                            run(index)
                        },
                    )
                }
            }
        }
    }
}

/** What the swipe uncovers: the side's first action in its colour, at the edge it comes from. */
@Composable
private fun Background(action: SwipeRowAction, leading: Boolean, shape: Shape) {
    val colors = MaterialTheme.colorScheme
    val tint = action.tone.toLongOrNull()?.let { Color(it.toInt()) }
    val (fill, ink) = when {
        action.tone == "destructive" -> colors.errorContainer to colors.onErrorContainer
        tint != null -> tint to if (tint.luminance() > 0.5f) Color.Black else Color.White
        else -> colors.secondaryContainer to colors.onSecondaryContainer
    }
    Row(
        Modifier.fillMaxSize().clip(shape).background(fill).padding(horizontal = 24.dp),
        horizontalArrangement = if (leading) Arrangement.Start else Arrangement.End,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Symbols.vector(action.symbol)?.let {
            Icon(it, contentDescription = null, tint = ink)
            Spacer(Modifier.width(8.dp))
        }
        Text(action.title, color = ink, style = MaterialTheme.typography.labelLarge)
    }
}
