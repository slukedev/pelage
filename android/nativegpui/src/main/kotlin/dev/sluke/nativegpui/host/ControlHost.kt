package dev.sluke.nativegpui.host

import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import dev.sluke.nativegpui.bridge.BatchDecoder
import dev.sluke.nativegpui.bridge.BatchFormatException
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.BatchSink
import dev.sluke.nativegpui.bridge.EventWriter
import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.bridge.ScrollAxis
import java.nio.ByteBuffer

/** One entry of the accessibility mirror: a GPUI node (dp, window coordinates) or a hosted control. */
sealed interface MirrorItem {
    data class Node(
        val id: Long,
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val role: Int,
        val states: Int,
        val actions: Int,
        val name: String,
        val value: String,
    ) : MirrorItem

    data class Control(val id: Long) : MirrorItem
}

/**
 * A window's hosted controls: applies each frame batch to the snapshot-state node tree the
 * [ControlLayer] composes, and sends the controls' events back. Main thread only.
 *
 * [send] is how events reach Rust; it receives the [EventWriter]'s finished buffer and its length.
 */
class ControlHost(private val send: (ByteBuffer, Int) -> Unit) : BatchSink {
    private val decoder = BatchDecoder()
    private val nodes = HashMap<Long, ControlNode>()
    private val events = EventWriter()

    /** Nodes directly under the layer root, in batch order; z orders them. */
    val roots = mutableStateListOf<ControlNode>()

    /** The window's sidebar, drawn as a list-detail beside or under the page. */
    var navigation by mutableStateOf<ControlNode?>(null)
        private set

    /** What the sidebar's list and the page's bar agree on. */
    val navigationUi = dev.sluke.nativegpui.navigation.NavigationUi()

    /** Where accessibility comes and goes; GPUI builds its tree only while a service is on. */
    private var mirrorNode: ControlNode? = null
    private var mirrorWanted = false

    /** GPUI's accessibility nodes with the hosted controls among them, in reading order. */
    var mirror by mutableStateOf<List<MirrorItem>>(emptyList())
        private set

    /** Each hosted control's place in [mirror]'s reading order. */
    var mirrorOrder by mutableStateOf<Map<Long, Int>>(emptyMap())
        private set

    private var pendingMirror: MutableList<MirrorItem>? = null
    private var pendingCount = 0

    /** File pickers and the colour sheet the app asked for. */
    var dialogs by mutableStateOf<ControlNode?>(null)
        private set

    /** The activity's Storage Access Framework pickers, set once it registered them. */
    var pickers: dev.sluke.nativegpui.dialogs.Pickers? = null

    /** The app's menu commands, offered as hardware keyboard shortcuts. */
    var keyCommands by mutableStateOf<ControlNode?>(null)
        private set

    /** GPUI's scroll areas in dp: x, y, width, height, axes per region. Not snapshot state. */
    private var regions = FloatArray(0)
    private var regionAxes = IntArray(0)
    private var regionCount = 0

    /** Applies one frame batch atomically. A malformed batch is logged and applies nothing. */
    fun apply(batch: ByteBuffer) {
        try {
            // The decoder validates the whole batch before the first sink call.
            Snapshot.withMutableSnapshot { decoder.apply(batch, this) }
        } catch (error: BatchFormatException) {
            Log.e(TAG, "frame batch refused", error)
        }
    }

    /** The scroll axes ([ScrollAxis] bits) of every GPUI scroll area holding the point, in dp. */
    fun scrollAxesAt(x: Float, y: Float): Int {
        var axes = 0
        for (i in 0 until regionCount) {
            val at = i * 4
            if (x >= regions[at] && y >= regions[at + 1] &&
                x < regions[at] + regions[at + 2] && y < regions[at + 1] + regions[at + 3]
            ) {
                axes = axes or regionAxes[i]
            }
        }
        return axes
    }

    fun sendBool(node: ControlNode, value: Boolean, channel: Int = 0) {
        events.bool(node.id, node.instance, channel, value)
        flush()
    }

    fun sendText(node: ControlNode, value: CharSequence, channel: Int = 0) {
        events.text(node.id, node.instance, channel, value)
        flush()
    }

    fun sendNumber(node: ControlNode, value: Double, channel: Int = 0) {
        events.number(node.id, node.instance, channel, value)
        flush()
    }

    fun sendTap(node: ControlNode, channel: Int = 0) {
        events.tap(node.id, node.instance, channel)
        flush()
    }

    /** [index] is the row's depth-first position in the whole menu tree. */
    fun sendMenuPick(node: ControlNode, index: Int, channel: Int = 0) {
        events.menuPick(node.id, node.instance, channel, index)
        flush()
    }

    fun sendMenuClose(node: ControlNode, channel: Int) {
        events.menuClose(node.id, node.instance, channel)
        flush()
    }

    /** An accessibility service is on (or went away); GPUI's tree is mirrored only while one is. */
    fun setA11yActive(active: Boolean) {
        mirrorWanted = active
        val node = mirrorNode ?: return
        events.bool(node.id, node.instance, MIRROR_ACTIVE, active)
        flush()
    }

    /** [action] (an `A11yAction` bit) on GPUI's node [target], with [argument] for set-text. */
    fun a11yAction(target: Long, action: Int, argument: CharSequence = "") {
        val node = mirrorNode ?: return
        events.a11yAction(node.id, node.instance, MIRROR_ACTION, target, action, argument)
        flush()
    }

    private fun flush() {
        val buffer = events.finish()
        try {
            send(buffer, buffer.limit())
        } finally {
            events.reset()
        }
    }

    override fun node(id: Long, instance: Int, kind: Int, layer: Int, parent: Long) {
        remove(id)
        val node = ControlNode(id, instance, kind)
        nodes[id] = node
        attach(node, parent)
        when (kind) {
            Kind.NAVIGATION -> navigation = node
            Kind.KEY_COMMANDS -> keyCommands = node
            Kind.DIALOGS -> dialogs = node
            Kind.A11Y_MIRROR -> {
                mirrorNode = node
                if (mirrorWanted) setA11yActive(true)
            }
        }
    }

    override fun remove(id: Long) {
        val node = nodes[id] ?: return
        detach(node)
        forget(node)
    }

    private fun forget(node: ControlNode) {
        nodes.remove(node.id)
        if (navigation === node) navigation = null
        if (keyCommands === node) keyCommands = null
        if (mirrorNode === node) mirrorNode = null
        if (dialogs === node) dialogs = null
        for (child in node.children) forget(child)
    }

    override fun parent(id: Long, parent: Long) {
        val node = nodes[id] ?: return
        detach(node)
        attach(node, parent)
    }

    private fun attach(node: ControlNode, parent: Long) {
        val holder = if (parent == 0L) null else nodes[parent]
        node.parent = holder
        (holder?.children ?: roots).add(node)
    }

    private fun detach(node: ControlNode) {
        (node.parent?.children ?: roots).remove(node)
        node.parent = null
    }

    override fun frame(id: Long, x: Float, y: Float, width: Float, height: Float) {
        val node = nodes[id] ?: return
        node.x = x
        node.y = y
        node.width = width
        node.height = height
    }

    override fun hidden(id: Long, hidden: Boolean) {
        nodes[id]?.hidden = hidden
    }

    override fun alpha(id: Long, alpha: Float) {
        nodes[id]?.alpha = alpha
    }

    private fun prop(id: Long, prop: Int, value: Any) {
        nodes[id]?.props?.set(prop, value)
    }

    override fun propBool(id: Long, prop: Int, value: Boolean) = prop(id, prop, value)

    override fun propInt(id: Long, prop: Int, value: Int) = prop(id, prop, value)

    override fun propLong(id: Long, prop: Int, value: Long) = prop(id, prop, value)

    override fun propFloat(id: Long, prop: Int, value: Float) = prop(id, prop, value)

    override fun propDouble(id: Long, prop: Int, value: Double) = prop(id, prop, value)

    override fun propString(id: Long, prop: Int, value: String) = prop(id, prop, value)

    override fun propStrings(id: Long, prop: Int, value: List<String>) = prop(id, prop, value)

    override fun propArgb(id: Long, prop: Int, argb: Int) = prop(id, prop, argb)

    override fun propMenu(id: Long, prop: Int, entries: List<BatchMenuEntry>) = prop(id, prop, entries)

    override fun propDoubleRange(id: Long, prop: Int, start: Double, end: Double) =
        prop(id, prop, start..end)

    override fun propIntRange(id: Long, prop: Int, start: Int, end: Int) = prop(id, prop, start..end)

    override fun propBools(id: Long, prop: Int, value: BooleanArray) = prop(id, prop, value)

    override fun propNull(id: Long, prop: Int) {
        nodes[id]?.props?.remove(prop)
    }

    override fun z(id: Long, z: Float) {
        nodes[id]?.z = z
    }

    // Focus traversal between hosted fields arrives with text fields (M4).
    override fun focusNext(from: Long, to: Long) = Unit

    override fun scrollRegions(count: Int) {
        if (regionAxes.size < count) {
            regions = FloatArray(count * 4)
            regionAxes = IntArray(count)
        }
        regionCount = 0
        Log.d(TAG, "GPUI scroll areas: $count")
    }

    override fun scrollRegion(x: Float, y: Float, width: Float, height: Float, axes: Int) {
        val at = regionCount * 4
        regions[at] = x
        regions[at + 1] = y
        regions[at + 2] = width
        regions[at + 3] = height
        regionAxes[regionCount] = axes and (ScrollAxis.HORIZONTAL or ScrollAxis.VERTICAL)
        regionCount++
    }

    override fun a11yBegin(count: Int) {
        pendingCount = count
        pendingMirror = ArrayList(count)
        if (count == 0) endMirror()
    }

    private fun addMirror(item: MirrorItem) {
        val pending = pendingMirror ?: return
        pending += item
        if (pending.size == pendingCount) endMirror()
    }

    private fun endMirror() {
        val items = pendingMirror ?: return
        pendingMirror = null
        mirror = items
        val order = HashMap<Long, Int>()
        items.forEachIndexed { at, item -> if (item is MirrorItem.Control) order[item.id] = at }
        mirrorOrder = order
    }

    override fun a11yNode(
        id: Long,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        role: Int,
        states: Int,
        actions: Int,
        name: String,
        value: String,
    ) = addMirror(MirrorItem.Node(id, x, y, width, height, role, states, actions, name, value))

    override fun a11yControl(id: Long) = addMirror(MirrorItem.Control(id))

    // Synchronized presentation arrives with M3; the swapchain path presents on its own.
    override fun present(mode: Int, token: Long) = Unit

    private companion object {
        const val TAG = "nativegpui"

        /** The mirror node's event channels, as `a11y.rs` numbers them. */
        const val MIRROR_ACTIVE = 0
        const val MIRROR_ACTION = 1
    }
}
