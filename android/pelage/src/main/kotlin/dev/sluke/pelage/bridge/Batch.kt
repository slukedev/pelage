package dev.sluke.pelage.bridge

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The frame batch did not follow the wire format in `src/platform/android/batch.rs`. Thrown before
 * any op reaches the [BatchSink], so a refused batch applies nothing.
 */
class BatchFormatException(
    reason: String,
    val offset: Int,
) : RuntimeException("malformed frame batch at byte $offset: $reason")

/** A menu row. [Item.checked] is 0 off, 1 on, 2 mixed; empty strings mean "none". */
sealed interface BatchMenuEntry {
    data class Item(
        val title: String,
        val symbol: String,
        val enabled: Boolean,
        val alternate: Boolean,
        val checked: Int,
        val hasDot: Boolean,
        val dotArgb: Int,
        val fileIcon: String,
        val keyEquivalent: String,
        val keyModifiers: Int,
        val submenu: List<BatchMenuEntry>,
    ) : BatchMenuEntry

    data object Separator : BatchMenuEntry

    /** A row Android does not show; it keeps the depth-first indices picks report. */
    data object View : BatchMenuEntry
}

/**
 * Receives one frame's ops in order. Rects are dp, relative to the node's parent; ids are never 0,
 * and an optional id of 0 means none (layer root, or the focus terminus). Every call happens inside
 * [BatchDecoder.apply], after the whole batch was validated.
 */
interface BatchSink {
    fun begin(windowId: Int, sequence: Long, flags: Int) {}

    fun node(id: Long, instance: Int, kind: Int, layer: Int, parent: Long)

    fun remove(id: Long)

    fun parent(id: Long, parent: Long)

    fun frame(id: Long, x: Float, y: Float, width: Float, height: Float)

    fun hidden(id: Long, hidden: Boolean)

    fun alpha(id: Long, alpha: Float)

    fun propBool(id: Long, prop: Int, value: Boolean)

    fun propInt(id: Long, prop: Int, value: Int)

    fun propLong(id: Long, prop: Int, value: Long)

    fun propFloat(id: Long, prop: Int, value: Float)

    fun propDouble(id: Long, prop: Int, value: Double)

    fun propString(id: Long, prop: Int, value: String)

    fun propStrings(id: Long, prop: Int, value: List<String>)

    fun propArgb(id: Long, prop: Int, argb: Int)

    fun propMenu(id: Long, prop: Int, entries: List<BatchMenuEntry>)

    fun propDoubleRange(id: Long, prop: Int, start: Double, end: Double)

    fun propIntRange(id: Long, prop: Int, start: Int, end: Int)

    fun propBools(id: Long, prop: Int, value: BooleanArray)

    /** Back to the composable's default. */
    fun propNull(id: Long, prop: Int)

    fun z(id: Long, z: Float)

    fun focusNext(from: Long, to: Long)

    /** Replaces the scroll regions; [scrollRegion] follows [count] times. */
    fun scrollRegions(count: Int)

    fun scrollRegion(x: Float, y: Float, width: Float, height: Float, axes: Int)

    /** Replaces the accessibility mirror; [a11yNode] and [a11yControl] follow [count] times. */
    fun a11yBegin(count: Int)

    fun a11yNode(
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
    )

    fun a11yControl(id: Long)

    fun present(mode: Int, token: Long)

    fun end() {}
}

/**
 * Decodes frame batches. Main thread only; reuse one instance per window so string decoding keeps
 * its scratch array. Frames, z, alpha and the other geometry ops allocate nothing; strings, lists
 * and menus allocate only the values they hand the sink.
 */
class BatchDecoder {
    private var scratch = ByteArray(256)
    private var buf: ByteBuffer = EMPTY
    private var base = 0
    private var end = 0
    private var at = 0
    private var sink: BatchSink? = null
    private var rx = 0f
    private var ry = 0f
    private var rw = 0f
    private var rh = 0f

    /**
     * Validates the batch between [buffer]'s position and limit, then hands every op to [sink].
     * Throws [BatchFormatException] before the first sink call if anything is malformed. Sets the
     * buffer's order to little endian and leaves its position and limit unchanged.
     */
    fun apply(buffer: ByteBuffer, sink: BatchSink) {
        validate(buffer)
        applyValidated(buffer, sink)
    }

    /** Throws [BatchFormatException] if [buffer] is not a well-formed batch. */
    fun validate(buffer: ByteBuffer) {
        walk(buffer, null)
    }

    /** Hands every op of [buffer], which [validate] accepted and is unchanged since, to [sink]. */
    fun applyValidated(buffer: ByteBuffer, sink: BatchSink) {
        walk(buffer, sink)
    }

    /** The op count of the last batch walked. */
    var ops = 0
        private set

    private fun walk(buffer: ByteBuffer, target: BatchSink?) {
        buffer.order(ByteOrder.LITTLE_ENDIAN)
        buf = buffer
        base = buffer.position()
        end = buffer.limit()
        at = base
        sink = target
        try {
            header()
        } finally {
            buf = EMPTY
            sink = null
        }
    }

    private fun header() {
        need(Wire.BATCH_HEADER_LEN)
        if (buf.getInt(at) != Wire.BATCH_MAGIC) fail("bad magic", base)
        val version = buf.getShort(at + 4).toInt() and 0xffff
        if (version != Wire.VERSION) fail("unsupported protocol version $version", base + 4)
        val flags = buf.getShort(at + 6).toInt() and 0xffff
        if (flags and KNOWN_FLAGS.inv() != 0) fail("unknown flags", base + 6)
        val window = buf.getInt(at + 8)
        val ops = buf.getInt(at + 12)
        if (ops < 0) fail("op count too large", base + 12)
        this.ops = ops
        val sequence = buf.getLong(at + 16)
        at += Wire.BATCH_HEADER_LEN
        sink?.begin(window, sequence, flags)
        repeat(ops) { op() }
        if (at != end) fail("trailing bytes")
        sink?.end()
    }

    private fun op() {
        val start = at
        when (u8()) {
            Op.NODE -> {
                val id = id()
                val instance = i32()
                val kind = u16()
                if (!Kind.isKnown(kind)) fail("unknown kind $kind", at - 2)
                val layer = u8()
                if (layer > 1) fail("unknown layer", at - 1)
                val parent = i64()
                sink?.node(id, instance, kind, layer, parent)
            }
            Op.REMOVE -> {
                val id = id()
                sink?.remove(id)
            }
            Op.PARENT -> {
                val id = id()
                val parent = i64()
                sink?.parent(id, parent)
            }
            Op.FRAME -> {
                val id = id()
                rect()
                sink?.frame(id, rx, ry, rw, rh)
            }
            Op.HIDDEN -> {
                val id = id()
                val hidden = bool()
                sink?.hidden(id, hidden)
            }
            Op.ALPHA -> {
                val id = id()
                val alpha = f32()
                if (!(alpha >= 0f && alpha <= 1f)) fail("alpha outside 0..1", at - 4)
                sink?.alpha(id, alpha)
            }
            Op.PROPS -> props()
            Op.Z -> {
                val count = count()
                repeat(count) {
                    val id = id()
                    val z = f32()
                    if (!z.isFinite()) fail("z is not finite", at - 4)
                    sink?.z(id, z)
                }
            }
            Op.FOCUS_NEXT -> {
                val from = id()
                val to = i64()
                sink?.focusNext(from, to)
            }
            Op.SCROLL -> {
                val count = count()
                sink?.scrollRegions(count)
                repeat(count) {
                    rect()
                    val axes = u8()
                    if (axes == 0 || axes and ALL_AXES.inv() != 0) fail("bad scroll axes", at - 1)
                    sink?.scrollRegion(rx, ry, rw, rh, axes)
                }
            }
            Op.A11Y -> a11y()
            Op.PRESENT -> {
                val mode = u8()
                if (!PresentMode.isKnown(mode)) fail("unknown present mode", at - 1)
                val token = i64()
                sink?.present(mode, token)
            }
            else -> fail("unknown op", start)
        }
    }

    private fun props() {
        val id = id()
        val count = count()
        repeat(count) {
            val propAt = at
            val prop = u16()
            val type = u8()
            val declared = propTypeOf(prop)
            if (declared < 0) fail("unknown prop $prop", propAt)
            if (type != PropType.NULL && type != declared) fail("prop $prop sent as type $type", propAt)
            val target = sink
            when (type) {
                PropType.BOOL -> bool().let { target?.propBool(id, prop, it) }
                PropType.I32 -> i32().let { target?.propInt(id, prop, it) }
                PropType.I64 -> i64().let { target?.propLong(id, prop, it) }
                PropType.F32 -> f32().let { target?.propFloat(id, prop, it) }
                PropType.F64 -> f64().let { target?.propDouble(id, prop, it) }
                PropType.STR -> str().let { target?.propString(id, prop, it) }
                PropType.STR_LIST -> strings().let { target?.propStrings(id, prop, it) }
                PropType.ARGB -> i32().let { target?.propArgb(id, prop, it) }
                PropType.MENU -> menu(1).let { target?.propMenu(id, prop, it) }
                PropType.NULL -> target?.propNull(id, prop)
                PropType.F64_RANGE -> {
                    val start = f64()
                    val end = f64()
                    target?.propDoubleRange(id, prop, start, end)
                }
                PropType.I32_RANGE -> {
                    val start = i32()
                    val end = i32()
                    target?.propIntRange(id, prop, start, end)
                }
                PropType.BOOL_LIST -> bools().let { target?.propBools(id, prop, it) }
                else -> fail("unknown prop type $type", propAt + 2)
            }
        }
    }

    private fun a11y() {
        val count = count()
        sink?.a11yBegin(count)
        repeat(count) {
            val tagAt = at
            when (u8()) {
                A11yTag.NODE -> {
                    val id = i64()
                    rect()
                    val role = u16()
                    if (!A11yRole.isKnown(role)) fail("unknown a11y role", at - 2)
                    val states = i32()
                    if (states and ALL_STATES.inv() != 0) fail("unknown a11y states", at - 4)
                    val actions = i32()
                    if (actions and ALL_ACTIONS.inv() != 0) fail("unknown a11y actions", at - 4)
                    val name = str()
                    val value = str()
                    sink?.a11yNode(id, rx, ry, rw, rh, role, states, actions, name, value)
                }
                A11yTag.CONTROL -> {
                    val id = id()
                    sink?.a11yControl(id)
                }
                else -> fail("unknown a11y entry", tagAt)
            }
        }
    }

    private fun menu(depth: Int): List<BatchMenuEntry> {
        val countAt = at
        val count = count()
        if (count == 0) return emptyList()
        if (depth > Wire.MAX_MENU_DEPTH) fail("menu nested too deep", countAt)
        val entries = if (sink != null) ArrayList<BatchMenuEntry>(count) else null
        repeat(count) {
            val tagAt = at
            when (u8()) {
                MenuTag.ITEM -> {
                    val flags = u8()
                    if (flags and ALL_MENU_FLAGS.inv() != 0) fail("unknown menu flags", at - 1)
                    val checked = u8()
                    if (checked > 2) fail("unknown check state", at - 1)
                    val title = str()
                    val symbol = str()
                    val hasDot = flags and MenuFlag.DOT != 0
                    val dot = if (hasDot) i32() else 0
                    val fileIcon = str()
                    val key = str()
                    val modifiers = u8()
                    if (modifiers and ALL_MODIFIERS.inv() != 0) fail("unknown modifiers", at - 1)
                    val submenu = menu(depth + 1)
                    entries?.add(
                        BatchMenuEntry.Item(
                            title = title,
                            symbol = symbol,
                            enabled = flags and MenuFlag.ENABLED != 0,
                            alternate = flags and MenuFlag.ALTERNATE != 0,
                            checked = checked,
                            hasDot = hasDot,
                            dotArgb = dot,
                            fileIcon = fileIcon,
                            keyEquivalent = key,
                            keyModifiers = modifiers,
                            submenu = submenu,
                        ),
                    )
                }
                MenuTag.SEPARATOR -> entries?.add(BatchMenuEntry.Separator)
                MenuTag.VIEW -> entries?.add(BatchMenuEntry.View)
                else -> fail("unknown menu entry", tagAt)
            }
        }
        return entries ?: emptyList()
    }

    private fun strings(): List<String> {
        val count = count()
        if (sink == null) {
            repeat(count) { str() }
            return emptyList()
        }
        val out = ArrayList<String>(count)
        repeat(count) { out.add(str()) }
        return out
    }

    private fun bools(): BooleanArray {
        val count = count()
        need(count)
        val out = if (sink != null) BooleanArray(count) else NO_BOOLS
        for (i in 0 until count) {
            val value = bool()
            if (sink != null) out[i] = value
        }
        return out
    }

    private fun need(bytes: Int) {
        if (bytes < 0 || end - at < bytes) fail("truncated")
    }

    /** [position] is absolute in the buffer; the exception reports it from the batch start. */
    private fun fail(
        reason: String,
        position: Int = at,
    ): Nothing = throw BatchFormatException(reason, position - base)

    private fun u8(): Int {
        need(1)
        return buf.get(at++).toInt() and 0xff
    }

    private fun u16(): Int {
        need(2)
        val value = buf.getShort(at).toInt() and 0xffff
        at += 2
        return value
    }

    private fun i32(): Int {
        need(4)
        val value = buf.getInt(at)
        at += 4
        return value
    }

    private fun i64(): Long {
        need(8)
        val value = buf.getLong(at)
        at += 8
        return value
    }

    private fun f32(): Float {
        need(4)
        val value = buf.getFloat(at)
        at += 4
        return value
    }

    private fun f64(): Double {
        need(8)
        val value = buf.getDouble(at)
        at += 8
        return value
    }

    private fun bool(): Boolean =
        when (u8()) {
            0 -> false
            1 -> true
            else -> fail("bool is not 0 or 1", at - 1)
        }

    private fun id(): Long {
        val id = i64()
        if (id == 0L) fail("node id 0", at - 8)
        return id
    }

    private fun count(): Int {
        val count = i32()
        if (count < 0) fail("count too large", at - 4)
        return count
    }

    private fun rect() {
        val start = at
        rx = f32()
        ry = f32()
        rw = f32()
        rh = f32()
        if (!(rx.isFinite() && ry.isFinite() && rw.isFinite() && rh.isFinite())) {
            fail("rect is not finite", start)
        }
        if (rw < 0f || rh < 0f) fail("rect has a negative size", start)
    }

    private fun str(): String {
        val start = at
        val length = count()
        need(length)
        if (sink == null) {
            if (!validUtf8(at, at + length)) fail("string is not UTF-8", start)
            at += length
            return ""
        }
        if (length == 0) return ""
        if (scratch.size < length) scratch = ByteArray(maxOf(length, scratch.size * 2))
        for (i in 0 until length) scratch[i] = buf.get(at + i)
        at += length
        return String(scratch, 0, length, Charsets.UTF_8)
    }

    /** Strict UTF-8: no overlong forms, no surrogates, nothing past U+10FFFF. */
    private fun validUtf8(from: Int, to: Int): Boolean {
        var i = from
        while (i < to) {
            val b0 = buf.get(i).toInt() and 0xff
            if (b0 < 0x80) {
                i++
                continue
            }
            val width: Int
            val min: Int
            when {
                b0 in 0xc2..0xdf -> {
                    width = 2
                    min = 0x80
                }
                b0 in 0xe0..0xef -> {
                    width = 3
                    min = 0x800
                }
                b0 in 0xf0..0xf4 -> {
                    width = 4
                    min = 0x10000
                }
                else -> return false
            }
            if (to - i < width) return false
            var cp = b0 and (0x7f shr width)
            for (k in 1 until width) {
                val b = buf.get(i + k).toInt() and 0xff
                if (b and 0xc0 != 0x80) return false
                cp = (cp shl 6) or (b and 0x3f)
            }
            if (cp < min || cp > 0x10ffff || cp in 0xd800..0xdfff) return false
            i += width
        }
        return true
    }

    private companion object {
        val EMPTY: ByteBuffer = ByteBuffer.allocate(0)
        val NO_BOOLS = BooleanArray(0)
        const val KNOWN_FLAGS = Flag.GEOMETRY or Flag.RESTACKED or Flag.A11Y
        const val ALL_AXES = ScrollAxis.HORIZONTAL or ScrollAxis.VERTICAL
        const val ALL_MENU_FLAGS = MenuFlag.ENABLED or MenuFlag.ALTERNATE or MenuFlag.DOT
        const val ALL_MODIFIERS =
            KeyModifier.CONTROL or KeyModifier.ALT or KeyModifier.SHIFT or KeyModifier.PLATFORM or
                KeyModifier.FUNCTION
        const val ALL_STATES =
            A11yState.CHECKED or A11yState.MIXED or A11yState.SELECTED or A11yState.DISABLED or
                A11yState.FOCUSED or A11yState.EXPANDED or A11yState.COLLAPSED
        const val ALL_ACTIONS =
            A11yAction.CLICK or A11yAction.LONG_CLICK or A11yAction.FOCUS or A11yAction.SCROLL_FORWARD or
                A11yAction.SCROLL_BACKWARD or A11yAction.SET_TEXT or A11yAction.INCREMENT or
                A11yAction.DECREMENT or A11yAction.EXPAND or A11yAction.COLLAPSE
    }
}

// The tables below mirror src/platform/android/batch.rs. A Rust unit test fails when they drift;
// `NG_WRITE_GOLDEN=1 cargo test --lib android::batch` rewrites them.
// BEGIN GENERATED
object Wire {
    const val VERSION = 4
    const val BATCH_MAGIC = 0x3142474e
    const val EVENT_MAGIC = 0x3145474e
    const val BATCH_HEADER_LEN = 24
    const val EVENT_HEADER_LEN = 16
    const val MAX_MENU_DEPTH = 16
}

object Op {
    const val NODE = 1
    const val REMOVE = 2
    const val FRAME = 3
    const val HIDDEN = 4
    const val ALPHA = 5
    const val PROPS = 6
    const val Z = 7
    const val FOCUS_NEXT = 8
    const val SCROLL = 9
    const val A11Y = 10
    const val PRESENT = 11
    const val PARENT = 12

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 -> true
            else -> false
        }
}

object Flag {
    const val GEOMETRY = 1
    const val RESTACKED = 2
    const val A11Y = 4

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 4 -> true
            else -> false
        }
}

object PropType {
    const val BOOL = 0
    const val I32 = 1
    const val I64 = 2
    const val F32 = 3
    const val F64 = 4
    const val STR = 5
    const val STR_LIST = 6
    const val ARGB = 7
    const val MENU = 8
    const val NULL = 9
    const val F64_RANGE = 10
    const val I32_RANGE = 11
    const val BOOL_LIST = 12

    fun isKnown(value: Int): Boolean =
        when (value) {
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 -> true
            else -> false
        }
}

object Kind {
    const val CLIP = 1
    const val BUTTON = 2
    const val CHECKBOX = 3
    const val RADIO = 4
    const val SWITCH = 5
    const val SEGMENTED = 6
    const val SLIDER = 7
    const val STEPPER = 8
    const val PROGRESS = 9
    const val SPINNER = 10
    const val LEVEL = 11
    const val TEXT_FIELD = 12
    const val SECURE_FIELD = 13
    const val SEARCH_FIELD = 14
    const val COMBO_BOX = 15
    const val POPUP = 16
    const val CONTEXT_MENU = 17
    const val COLOR_WELL = 18
    const val DATE_PICKER = 19
    const val PATH_CONTROL = 20
    const val LABEL = 21
    const val SYMBOL = 22
    const val RASTER = 23
    const val RULE = 24
    const val FORM = 25
    const val FORM_SECTION = 26
    const val FORM_ROW = 27
    const val SLOT = 28
    const val ALERT = 29
    const val SNACKBAR = 30
    const val TOP_APP_BAR = 31
    const val TEXT_VIEW = 32
    const val TABS = 33
    const val LINK = 34
    const val BANNER = 35
    const val STATUS_PAGE = 36
    const val SPLIT_BUTTON = 37
    const val NAVIGATION = 40
    const val KEY_COMMANDS = 41
    const val A11Y_MIRROR = 42
    const val DIALOGS = 43
    const val TAB_BAR = 44
    const val PAGE_CHROME = 45
    const val SHEET = 46

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 40, 41, 42, 43, 44, 45, 46 -> true
            else -> false
        }
}

object Prop {
    const val ENABLED = 1
    const val ACCESSIBILITY_LABEL = 2
    const val CONTROL_SIZE = 3
    const val TITLE = 4
    const val SYMBOL = 5
    const val TRAILING_SYMBOL = 6
    const val FONT_SIZE = 7
    const val FONT_WEIGHT = 8
    const val WIDTH = 9
    const val FILL_WIDTH = 10
    const val BUTTON_KIND = 11
    const val ON = 12
    const val IS_DEFAULT = 13
    const val SQUARE = 14
    const val CHECKED = 15
    const val ALLOWS_MIXED = 16
    const val SELECTED_INDEX = 17
    const val ITEMS = 18
    const val SYMBOLS = 19
    const val SEGMENTS_ENABLED = 20
    const val TRACKING_MODE = 21
    const val SEGMENTS_SELECTED = 22
    const val VALUE = 23
    const val RANGE = 24
    const val TICKS = 25
    const val SNAP_TO_TICKS = 26
    const val VERTICAL = 27
    const val INCREMENT = 28
    const val WRAPS = 29
    const val AUTOREPEAT = 30
    const val INDETERMINATE = 31
    const val LEVEL_STYLE = 32
    const val WARNING_VALUE = 33
    const val CRITICAL_VALUE = 34
    const val EDITABLE = 35
    const val TEXT = 36
    const val TEXT_GENERATION = 37
    const val SELECTION = 38
    const val PLACEHOLDER = 39
    const val IS_ERROR = 40
    const val BORDERLESS = 41
    const val COMMANDS = 42
    const val MENU = 43
    const val PULL_DOWN = 44
    const val OPENS_ON_CLICK = 45
    const val MENU_ORIGIN = 46
    const val COLOR = 47
    const val TINT = 48
    const val SUPPORTS_ALPHA = 49
    const val STYLE = 50
    const val DATE_ELEMENTS = 51
    const val TITLES = 52
    const val EMPHASIZED = 53
    const val ALIGN = 54
    const val TABULAR = 55
    const val TRUNCATES = 56
    const val UNTINTED = 57
    const val IMAGE_HANDLE = 58
    const val CORNER_RADIUS = 59
    const val SUBTITLE = 60
    const val DESTRUCTIVE = 61
    const val DESCRIPTION = 62
    const val ROW_STYLE = 63
    const val EXPANDED = 64
    const val ACTIVATABLE = 65
    const val BUTTON_ROLES = 66
    const val CANCEL_INDEX = 67
    const val LEAVING = 68
    const val LINES = 69
    const val ACTION_TITLE = 70
    const val SEVERITY = 71
    const val COMPACT = 72
    const val OPEN_SERIAL = 90
    const val ANCHOR = 91
    const val ACTIONS = 92
    const val TOOLBAR = 93
    const val RESULTS = 94
    const val SUGGESTIONS = 95
    const val SHOWN = 96
    const val CUTOUT = 97
    const val CUTOUT_TOP = 98
    const val SWIPES = 99

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99 -> true
            else -> false
        }
}

object PresentMode {
    const val DIRECT = 0
    const val MERGE_ON_DRAW = 1

    fun isKnown(value: Int): Boolean =
        when (value) {
            0, 1 -> true
            else -> false
        }
}

object ScrollAxis {
    const val HORIZONTAL = 1
    const val VERTICAL = 2

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2 -> true
            else -> false
        }
}

object MenuTag {
    const val ITEM = 0
    const val SEPARATOR = 1
    const val VIEW = 2

    fun isKnown(value: Int): Boolean =
        when (value) {
            0, 1, 2 -> true
            else -> false
        }
}

object MenuFlag {
    const val ENABLED = 1
    const val ALTERNATE = 2
    const val DOT = 4

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 4 -> true
            else -> false
        }
}

object KeyModifier {
    const val CONTROL = 1
    const val ALT = 2
    const val SHIFT = 4
    const val PLATFORM = 8
    const val FUNCTION = 16

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 4, 8, 16 -> true
            else -> false
        }
}

object A11yTag {
    const val NODE = 0
    const val CONTROL = 1

    fun isKnown(value: Int): Boolean =
        when (value) {
            0, 1 -> true
            else -> false
        }
}

object A11yRole {
    const val UNKNOWN = 0
    const val BUTTON = 1
    const val CHECKBOX = 2
    const val SWITCH = 3
    const val RADIO_BUTTON = 4
    const val SLIDER = 5
    const val TEXT_FIELD = 6
    const val IMAGE = 7
    const val HEADING = 8
    const val LINK = 9
    const val TAB = 10
    const val LIST_ITEM = 11
    const val PROGRESS_BAR = 12
    const val COMBO_BOX = 13
    const val TEXT = 14
    const val SCROLL_VIEW = 15
    const val GROUP = 16

    fun isKnown(value: Int): Boolean =
        when (value) {
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 -> true
            else -> false
        }
}

object A11yState {
    const val CHECKED = 1
    const val MIXED = 2
    const val SELECTED = 4
    const val DISABLED = 8
    const val FOCUSED = 16
    const val EXPANDED = 32
    const val COLLAPSED = 64

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 4, 8, 16, 32, 64 -> true
            else -> false
        }
}

object A11yAction {
    const val CLICK = 1
    const val LONG_CLICK = 2
    const val FOCUS = 4
    const val SCROLL_FORWARD = 8
    const val SCROLL_BACKWARD = 16
    const val SET_TEXT = 32
    const val INCREMENT = 64
    const val DECREMENT = 128
    const val EXPAND = 256
    const val COLLAPSE = 512

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 4, 8, 16, 32, 64, 128, 256, 512 -> true
            else -> false
        }
}

object EventKind {
    const val BOOL = 1
    const val INT = 2
    const val NUMBER = 3
    const val TEXT = 4
    const val TAP = 5
    const val MENU_PICK = 6
    const val MENU_CLOSE = 7
    const val TEXT_EDIT = 8
    const val SUBMIT = 9
    const val CANCEL = 10
    const val FOCUS = 11
    const val COMMAND = 12
    const val SIZE = 13
    const val COLOR = 14
    const val A11Y_ACTION = 15

    fun isKnown(value: Int): Boolean =
        when (value) {
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 -> true
            else -> false
        }
}

/** The wire type each [Prop] is sent with, or -1 for an unknown prop. */
fun propTypeOf(prop: Int): Int =
    when (prop) {
        Prop.ENABLED -> PropType.BOOL
        Prop.ACCESSIBILITY_LABEL -> PropType.STR
        Prop.CONTROL_SIZE -> PropType.I32
        Prop.TITLE -> PropType.STR
        Prop.SYMBOL -> PropType.STR
        Prop.TRAILING_SYMBOL -> PropType.STR
        Prop.FONT_SIZE -> PropType.F32
        Prop.FONT_WEIGHT -> PropType.I32
        Prop.WIDTH -> PropType.F32
        Prop.FILL_WIDTH -> PropType.BOOL
        Prop.BUTTON_KIND -> PropType.I32
        Prop.ON -> PropType.BOOL
        Prop.IS_DEFAULT -> PropType.BOOL
        Prop.SQUARE -> PropType.F32
        Prop.CHECKED -> PropType.I32
        Prop.ALLOWS_MIXED -> PropType.BOOL
        Prop.SELECTED_INDEX -> PropType.I32
        Prop.ITEMS -> PropType.STR_LIST
        Prop.SYMBOLS -> PropType.STR_LIST
        Prop.SEGMENTS_ENABLED -> PropType.BOOL_LIST
        Prop.TRACKING_MODE -> PropType.I32
        Prop.SEGMENTS_SELECTED -> PropType.BOOL_LIST
        Prop.VALUE -> PropType.F64
        Prop.RANGE -> PropType.F64_RANGE
        Prop.TICKS -> PropType.I32
        Prop.SNAP_TO_TICKS -> PropType.BOOL
        Prop.VERTICAL -> PropType.BOOL
        Prop.INCREMENT -> PropType.F64
        Prop.WRAPS -> PropType.BOOL
        Prop.AUTOREPEAT -> PropType.BOOL
        Prop.INDETERMINATE -> PropType.BOOL
        Prop.LEVEL_STYLE -> PropType.I32
        Prop.WARNING_VALUE -> PropType.F64
        Prop.CRITICAL_VALUE -> PropType.F64
        Prop.EDITABLE -> PropType.BOOL
        Prop.TEXT -> PropType.STR
        Prop.TEXT_GENERATION -> PropType.I64
        Prop.SELECTION -> PropType.I32_RANGE
        Prop.PLACEHOLDER -> PropType.STR
        Prop.IS_ERROR -> PropType.BOOL
        Prop.BORDERLESS -> PropType.BOOL
        Prop.COMMANDS -> PropType.STR_LIST
        Prop.MENU -> PropType.MENU
        Prop.PULL_DOWN -> PropType.BOOL
        Prop.OPENS_ON_CLICK -> PropType.BOOL
        Prop.MENU_ORIGIN -> PropType.I32
        Prop.COLOR -> PropType.ARGB
        Prop.TINT -> PropType.ARGB
        Prop.SUPPORTS_ALPHA -> PropType.BOOL
        Prop.STYLE -> PropType.I32
        Prop.DATE_ELEMENTS -> PropType.I32
        Prop.TITLES -> PropType.STR_LIST
        Prop.EMPHASIZED -> PropType.BOOL
        Prop.ALIGN -> PropType.I32
        Prop.TABULAR -> PropType.BOOL
        Prop.TRUNCATES -> PropType.BOOL
        Prop.UNTINTED -> PropType.BOOL
        Prop.IMAGE_HANDLE -> PropType.I64
        Prop.CORNER_RADIUS -> PropType.F32
        Prop.SUBTITLE -> PropType.STR
        Prop.DESTRUCTIVE -> PropType.BOOL
        Prop.DESCRIPTION -> PropType.STR
        Prop.ROW_STYLE -> PropType.I32
        Prop.EXPANDED -> PropType.BOOL
        Prop.ACTIVATABLE -> PropType.BOOL
        Prop.BUTTON_ROLES -> PropType.STR_LIST
        Prop.CANCEL_INDEX -> PropType.I32
        Prop.LEAVING -> PropType.BOOL
        Prop.LINES -> PropType.I32
        Prop.ACTION_TITLE -> PropType.STR
        Prop.SEVERITY -> PropType.I32
        Prop.COMPACT -> PropType.BOOL
        Prop.OPEN_SERIAL -> PropType.I64
        Prop.ANCHOR -> PropType.F64_RANGE
        Prop.ACTIONS -> PropType.STR_LIST
        Prop.TOOLBAR -> PropType.STR_LIST
        Prop.RESULTS -> PropType.STR_LIST
        Prop.SUGGESTIONS -> PropType.STR_LIST
        Prop.SHOWN -> PropType.BOOL
        Prop.CUTOUT -> PropType.F64_RANGE
        Prop.CUTOUT_TOP -> PropType.F64
        Prop.SWIPES -> PropType.STR_LIST
        else -> -1
    }
// END GENERATED
