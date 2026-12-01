package dev.sluke.nativegpui.host

import android.util.Log
import dev.sluke.nativegpui.DebugLog
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.focus.FocusRequester
import dev.sluke.nativegpui.bridge.BatchDecoder
import dev.sluke.nativegpui.bridge.BatchFormatException
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.BatchSink
import dev.sluke.nativegpui.bridge.EventWriter
import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.bridge.ScrollAxis
import java.nio.ByteBuffer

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

    fun sendInt(node: ControlNode, value: Long, channel: Int = 0) {
        events.int(node.id, node.instance, channel, value)
        flush()
    }

    fun sendCancel(node: ControlNode, channel: Int = 0) {
        events.cancel(node.id, node.instance, channel)
        flush()
    }

    fun sendNumber(node: ControlNode, value: Double, channel: Int = 0) {
        events.number(node.id, node.instance, channel, value)
        flush()
    }

    fun sendText(node: ControlNode, value: CharSequence, channel: Int = 0) {
        events.text(node.id, node.instance, channel, value)
        flush()
    }

    fun sendTap(node: ControlNode, channel: Int = 0) {
        events.tap(node.id, node.instance, channel)
        flush()
    }

    fun sendMenuPick(node: ControlNode, index: Int, channel: Int = 0) {
        events.menuPick(node.id, node.instance, channel, index)
        flush()
    }

    fun sendTextEdit(node: ControlNode, generation: Long, start: Int, end: Int, text: CharSequence) {
        events.textEdit(node.id, node.instance, 0, generation, start, end, text)
        flush()
    }

    fun sendSubmit(node: ControlNode, text: CharSequence, channel: Int) {
        events.submit(node.id, node.instance, channel, text)
        flush()
    }

    fun sendCommand(node: ControlNode, name: CharSequence, channel: Int) {
        events.command(node.id, node.instance, channel, name)
        flush()
    }

    fun sendColor(node: ControlNode, argb: Int, channel: Int = 0) {
        events.color(node.id, node.instance, channel, argb)
        flush()
    }

    /** Hosted fields by node, so one can hand focus to the next (`FOCUS_NEXT`). */
    private val focusable = HashMap<Long, FocusRequester>()
    private val nextFocus = HashMap<Long, Long>()

    fun registerFocus(id: Long, requester: FocusRequester) {
        focusable[id] = requester
    }

    fun unregisterFocus(id: Long, requester: FocusRequester) {
        if (focusable[id] === requester) focusable.remove(id)
    }

    /** Whether focus moves on from `id` to another hosted field rather than back to GPUI. */
    fun hasNext(id: Long): Boolean = nextFocus[id]?.let { it in focusable } == true

    /**
     * Moves focus to the field after `id`. Returns false at the end of the chain, where focus
     * goes back to GPUI's surface: the caller clears Compose focus and the keyboard.
     */
    fun focusAfter(id: Long): Boolean {
        val next = nextFocus[id]?.let(focusable::get) ?: return false
        next.requestFocus()
        return true
    }

    /**
     * The axes the hosted control under a point drags along itself, in dp. A drag along one of
     * them stays the control's even inside a GPUI scroll area, as a slider keeps its drags in a
     * scrolling list.
     */
    fun ownDragAxesAt(x: Float, y: Float): Int = dragAxes(roots, x, y)

    private fun dragAxes(nodes: List<ControlNode>, x: Float, y: Float): Int {
        for (i in nodes.indices.reversed()) {
            val node = nodes[i]
            if (node.hidden) continue
            val inside = x >= node.x && y >= node.y && x < node.x + node.width && y < node.y + node.height
            if (!inside) continue
            if (node.kind == Kind.CLIP) {
                val axes = dragAxes(node.children, x - node.x, y - node.y)
                if (axes != 0) return axes
                continue
            }
            return when (node.kind) {
                Kind.SLIDER ->
                    if (node.bool(Prop.VERTICAL, false)) ScrollAxis.VERTICAL else ScrollAxis.HORIZONTAL
                else -> 0
            }
        }
        return 0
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
    }

    override fun remove(id: Long) {
        val node = nodes[id] ?: return
        detach(node)
        forget(node)
    }

    private fun forget(node: ControlNode) {
        nodes.remove(node.id)
        nextFocus.remove(node.id)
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

    override fun focusNext(from: Long, to: Long) {
        if (to == 0L) nextFocus.remove(from) else nextFocus[from] = to
    }

    override fun scrollRegions(count: Int) {
        if (regionAxes.size < count) {
            regions = FloatArray(count * 4)
            regionAxes = IntArray(count)
        }
        regionCount = 0
        DebugLog.d(TAG) { "GPUI scroll areas: $count" }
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

    // The accessibility mirror arrives with M4.
    override fun a11yBegin(count: Int) = Unit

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
    ) = Unit

    override fun a11yControl(id: Long) = Unit

    // Synchronized presentation arrives with M3; the swapchain path presents on its own.
    override fun present(mode: Int, token: Long) = Unit

    private companion object {
        const val TAG = "nativegpui"
    }
}
