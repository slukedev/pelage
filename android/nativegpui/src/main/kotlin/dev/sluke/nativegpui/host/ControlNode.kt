package dev.sluke.nativegpui.host

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * One hosted node as the frame batch describes it. Every field is its own snapshot state, read
 * where it matters: position and z only in placement, size only in measurement, props only by
 * the composable that draws them. A node that only moved is re-placed without recomposing.
 */
@Stable
class ControlNode(val id: Long, val instance: Int, val kind: Int) {
    var parent: ControlNode? = null

    /** dp, relative to the parent. */
    var x by mutableFloatStateOf(0f)
    var y by mutableFloatStateOf(0f)
    var width by mutableFloatStateOf(0f)
    var height by mutableFloatStateOf(0f)
    var z by mutableFloatStateOf(0f)
    var alpha by mutableFloatStateOf(1f)
    var hidden by mutableStateOf(false)

    val children = mutableStateListOf<ControlNode>()

    /** Prop values by `Prop` id; a missing key means the composable's default. */
    val props = mutableStateMapOf<Int, Any>()

    fun bool(prop: Int, default: Boolean): Boolean = props[prop] as? Boolean ?: default

    fun int(prop: Int, default: Int): Int = props[prop] as? Int ?: default

    fun double(prop: Int, default: Double): Double = props[prop] as? Double ?: default

    fun string(prop: Int): String? = props[prop] as? String
}
