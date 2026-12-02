package dev.sluke.nativegpui.bridge

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Collects control events for Rust in one direct buffer, in the format
 * `src/platform/android/batch.rs` documents. Main thread only. Write events, hand [finish]'s
 * buffer to the bridge, then [reset]. Each event carries the `NODE` instance it was produced under,
 * so Rust drops events for nodes removed or rebuilt since. The buffer is reused and grows only when
 * an event does not fit, and goes back to its first size after an oversized one (a huge paste);
 * strings are encoded straight into it without allocating.
 */
class EventWriter(
    initialCapacity: Int = 1024,
) {
    private val initial = maxOf(initialCapacity, Wire.EVENT_HEADER_LEN)
    private var buf: ByteBuffer = allocate(initial)
    private var count = 0
    private var sequence = 0

    init {
        reset()
    }

    val isEmpty: Boolean get() = count == 0

    /** The buffer [finish] returns; a new object only after growing or shrinking. */
    val buffer: ByteBuffer get() = buf

    fun reset() {
        if (buf.capacity() > maxOf(initial, SHRINK_ABOVE)) buf = allocate(initial)
        buf.clear()
        buf.position(Wire.EVENT_HEADER_LEN)
        count = 0
    }

    /** Seals the header and returns the buffer with position 0 and limit at the last event. */
    fun finish(): ByteBuffer {
        sequence++
        buf.putInt(0, Wire.EVENT_MAGIC)
        buf.putShort(4, Wire.VERSION.toShort())
        buf.putShort(6, 0)
        buf.putInt(8, count)
        buf.putInt(12, sequence)
        buf.flip()
        return buf
    }

    fun bool(node: Long, instance: Int, channel: Int, value: Boolean) {
        head(EventKind.BOOL, node, instance, channel, 1)
        buf.put(if (value) 1 else 0)
    }

    fun int(node: Long, instance: Int, channel: Int, value: Long) {
        head(EventKind.INT, node, instance, channel, 8)
        buf.putLong(value)
    }

    fun number(node: Long, instance: Int, channel: Int, value: Double) {
        head(EventKind.NUMBER, node, instance, channel, 8)
        buf.putDouble(value)
    }

    fun text(node: Long, instance: Int, channel: Int, value: CharSequence) {
        val length = utf8Length(value)
        head(EventKind.TEXT, node, instance, channel, 4 + length)
        putString(value, length)
    }

    fun tap(node: Long, instance: Int, channel: Int = 0) {
        head(EventKind.TAP, node, instance, channel, 0)
    }

    /** [index] is the row's depth-first position in the whole menu tree. */
    fun menuPick(node: Long, instance: Int, channel: Int, index: Int) {
        require(index >= 0) { "menu index $index" }
        head(EventKind.MENU_PICK, node, instance, channel, 4)
        buf.putInt(index)
    }

    fun menuClose(node: Long, instance: Int, channel: Int) {
        head(EventKind.MENU_CLOSE, node, instance, channel, 0)
    }

    /** The field's text after an edit; the selection is in UTF-16 offsets. */
    fun textEdit(
        node: Long,
        instance: Int,
        channel: Int,
        generation: Long,
        selectionStart: Int,
        selectionEnd: Int,
        text: CharSequence,
    ) {
        val length = utf8Length(text)
        head(EventKind.TEXT_EDIT, node, instance, channel, 8 + 4 + 4 + 4 + length)
        buf.putLong(generation)
        buf.putInt(selectionStart)
        buf.putInt(selectionEnd)
        putString(text, length)
    }

    fun submit(node: Long, instance: Int, channel: Int, text: CharSequence) {
        val length = utf8Length(text)
        head(EventKind.SUBMIT, node, instance, channel, 4 + length)
        putString(text, length)
    }

    fun cancel(node: Long, instance: Int, channel: Int) {
        head(EventKind.CANCEL, node, instance, channel, 0)
    }

    fun focus(node: Long, instance: Int, channel: Int, gained: Boolean) {
        head(EventKind.FOCUS, node, instance, channel, 1)
        buf.put(if (gained) 1 else 0)
    }

    /** A hardware key command the app listens for, named as on macOS, e.g. `moveUp:`. */
    fun command(node: Long, instance: Int, channel: Int, name: CharSequence) {
        val length = utf8Length(name)
        head(EventKind.COMMAND, node, instance, channel, 4 + length)
        putString(name, length)
    }

    /** The control's laid-out size in dp, so Rust can correct a cached measurement. */
    fun size(node: Long, instance: Int, channel: Int, width: Float, height: Float) {
        head(EventKind.SIZE, node, instance, channel, 8)
        buf.putFloat(width)
        buf.putFloat(height)
    }

    fun color(node: Long, instance: Int, channel: Int, argb: Int) {
        head(EventKind.COLOR, node, instance, channel, 4)
        buf.putInt(argb)
    }

    /** An action on a mirrored GPUI node: window level, so node and instance are 0. */
    fun a11yAction(target: Long, action: Int, argument: CharSequence = "") {
        val length = utf8Length(argument)
        head(EventKind.A11Y_ACTION, 0, 0, 0, 8 + 4 + 4 + length)
        buf.putLong(target)
        buf.putInt(action)
        putString(argument, length)
    }

    /** An action on a mirrored GPUI node, routed through the window's mirror node. */
    fun a11yAction(node: Long, instance: Int, channel: Int, target: Long, action: Int, argument: CharSequence) {
        val length = utf8Length(argument)
        head(EventKind.A11Y_ACTION, node, instance, channel, 8 + 4 + 4 + length)
        buf.putLong(target)
        buf.putInt(action)
        putString(argument, length)
    }

    private fun head(kind: Int, node: Long, instance: Int, channel: Int, payload: Int) {
        require(channel in 0..0xffff) { "channel $channel" }
        ensure(1 + 8 + 4 + 2 + payload)
        buf.put(kind.toByte())
        buf.putLong(node)
        buf.putInt(instance)
        buf.putShort(channel.toShort())
        count++
    }

    private fun ensure(bytes: Int) {
        if (buf.remaining() >= bytes) return
        val needed = buf.position().toLong() + bytes
        require(needed <= MAX_CAPACITY) { "event buffer would exceed $MAX_CAPACITY bytes" }
        val grown = allocate(maxOf(needed, buf.capacity() * 2L).coerceAtMost(MAX_CAPACITY.toLong()).toInt())
        buf.flip()
        grown.put(buf)
        buf = grown
    }

    /** Writes the length and UTF-8 bytes; unpaired surrogates become U+FFFD. */
    private fun putString(text: CharSequence, length: Int) {
        buf.putInt(length)
        var i = 0
        val n = text.length
        while (i < n) {
            val c = text[i]
            val code = c.code
            when {
                code < 0x80 -> buf.put(code.toByte())
                code < 0x800 -> {
                    buf.put((0xc0 or (code shr 6)).toByte())
                    buf.put((0x80 or (code and 0x3f)).toByte())
                }
                Character.isHighSurrogate(c) && i + 1 < n && Character.isLowSurrogate(text[i + 1]) -> {
                    val cp = Character.toCodePoint(c, text[i + 1])
                    buf.put((0xf0 or (cp shr 18)).toByte())
                    buf.put((0x80 or ((cp shr 12) and 0x3f)).toByte())
                    buf.put((0x80 or ((cp shr 6) and 0x3f)).toByte())
                    buf.put((0x80 or (cp and 0x3f)).toByte())
                    i++
                }
                Character.isSurrogate(c) -> {
                    buf.put(0xef.toByte())
                    buf.put(0xbf.toByte())
                    buf.put(0xbd.toByte())
                }
                else -> {
                    buf.put((0xe0 or (code shr 12)).toByte())
                    buf.put((0x80 or ((code shr 6) and 0x3f)).toByte())
                    buf.put((0x80 or (code and 0x3f)).toByte())
                }
            }
            i++
        }
    }

    private fun utf8Length(text: CharSequence): Int {
        var bytes = 0L
        var i = 0
        val n = text.length
        while (i < n) {
            val c = text[i]
            bytes +=
                when {
                    c.code < 0x80 -> 1
                    c.code < 0x800 -> 2
                    Character.isHighSurrogate(c) && i + 1 < n && Character.isLowSurrogate(text[i + 1]) -> {
                        i++
                        4
                    }
                    else -> 3
                }
            i++
        }
        require(bytes <= MAX_CAPACITY) { "string too long for an event" }
        return bytes.toInt()
    }

    private companion object {
        /** Far beyond any real event; keeps every length a positive `Int`. */
        const val MAX_CAPACITY = 1 shl 30

        /** Larger than this, the buffer is let go once its events are delivered. */
        const val SHRINK_ABOVE = 1 shl 20

        fun allocate(capacity: Int): ByteBuffer = ByteBuffer.allocateDirect(capacity).order(ByteOrder.LITTLE_ENDIAN)
    }
}
