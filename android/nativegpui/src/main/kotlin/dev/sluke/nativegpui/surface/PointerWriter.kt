package dev.sluke.nativegpui.surface

import android.os.Build
import android.view.MotionEvent

/**
 * Packs a MotionEvent for `NativeBridge.nativeTouch` into arrays it reuses, so a 120 Hz stream
 * allocates nothing. Per entry: four floats (x, y, then pressure, or the vertical and
 * horizontal wheel axes for a scroll) and three longs (pointer id, phase, event time in ns),
 * after two leading longs (tool, button state). Historical samples come first.
 */
class PointerWriter {
    var samples = FloatArray(4 * 16)
        private set
    var meta = LongArray(2 + 3 * 16)
        private set
    var count = 0
        private set

    /** Fills the arrays from [event]; returns false for actions GPUI has no use for. */
    fun write(event: MotionEvent): Boolean {
        count = 0
        val action = event.actionMasked
        val actionIndex = event.actionIndex
        ensure(event.pointerCount * (event.historySize + 1))
        meta[0] = tool(event.getToolType(actionIndex))
        meta[1] = event.buttonState.toLong()
        when (action) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN ->
                current(event, actionIndex, PHASE_DOWN)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP ->
                current(event, actionIndex, PHASE_UP)
            MotionEvent.ACTION_CANCEL ->
                for (p in 0 until event.pointerCount) current(event, p, PHASE_CANCEL)
            MotionEvent.ACTION_MOVE -> {
                for (h in 0 until event.historySize) {
                    for (p in 0 until event.pointerCount) {
                        put(
                            event.getPointerId(p), PHASE_MOVE,
                            event.getHistoricalX(p, h), event.getHistoricalY(p, h),
                            event.getHistoricalPressure(p, h), 0f,
                            event.getHistoricalEventTime(h) * NANOS_PER_MILLI,
                        )
                    }
                }
                for (p in 0 until event.pointerCount) current(event, p, PHASE_MOVE)
            }
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE ->
                current(event, actionIndex, PHASE_HOVER)
            MotionEvent.ACTION_HOVER_EXIT -> current(event, actionIndex, PHASE_HOVER_EXIT)
            MotionEvent.ACTION_SCROLL -> put(
                event.getPointerId(actionIndex), PHASE_SCROLL,
                event.getX(actionIndex), event.getY(actionIndex),
                event.getAxisValue(MotionEvent.AXIS_VSCROLL, actionIndex),
                event.getAxisValue(MotionEvent.AXIS_HSCROLL, actionIndex),
                time(event),
            )
            else -> return false
        }
        return count > 0
    }

    private fun current(event: MotionEvent, index: Int, phase: Long) {
        put(
            event.getPointerId(index), phase, event.getX(index), event.getY(index),
            event.getPressure(index), 0f, time(event),
        )
    }

    private fun time(event: MotionEvent): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) event.eventTimeNanos
        else event.eventTime * NANOS_PER_MILLI

    private fun put(id: Int, phase: Long, x: Float, y: Float, a: Float, b: Float, nanos: Long) {
        ensure(count + 1)
        val f = count * 4
        samples[f] = x
        samples[f + 1] = y
        samples[f + 2] = a
        samples[f + 3] = b
        val m = 2 + count * 3
        meta[m] = id.toLong()
        meta[m + 1] = phase
        meta[m + 2] = nanos
        count++
    }

    private fun ensure(entries: Int) {
        if (samples.size < entries * 4) samples = samples.copyOf(entries * 4)
        if (meta.size < 2 + entries * 3) meta = meta.copyOf(2 + entries * 3)
    }

    private fun tool(type: Int): Long = when (type) {
        MotionEvent.TOOL_TYPE_STYLUS, MotionEvent.TOOL_TYPE_ERASER -> 1
        MotionEvent.TOOL_TYPE_MOUSE -> 2
        else -> 0
    }

    private companion object {
        const val PHASE_DOWN = 0L
        const val PHASE_MOVE = 1L
        const val PHASE_UP = 2L
        const val PHASE_CANCEL = 3L
        const val PHASE_HOVER = 4L
        const val PHASE_SCROLL = 5L
        const val PHASE_HOVER_EXIT = 6L
        const val NANOS_PER_MILLI = 1_000_000L
    }
}
