package dev.sluke.nativegpui.host

import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.feedback.FeedbackMetrics
import java.nio.ByteBuffer

/**
 * Fitting sizes for hosted controls, asked by Rust while GPUI lays out (`measureControl`). Sizes
 * are dp packed as two 1/64 dp integers, width in the high word; -1 means unknown.
 */
object Metrics {
    /** M3 switch: a 52 x 32 dp track (Material's switch tokens) in a 48 dp touch target. */
    private const val SWITCH_WIDTH = 52f
    private const val SWITCH_HEIGHT = 32f
    private const val TOUCH_TARGET = 48f

    fun measure(kind: Int, props: ByteBuffer?): Long =
        when (kind) {
            Kind.SWITCH -> pack(SWITCH_WIDTH, maxOf(SWITCH_HEIGHT, TOUCH_TARGET))
            Kind.SNACKBAR -> FeedbackMetrics.snackbar(props)
            else -> -1L
        }

    fun pack(width: Float, height: Float): Long =
        ((width * 64).toLong() shl 32) or ((height * 64).toLong() and 0xffffffffL)
}
