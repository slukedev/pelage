package dev.sluke.nativegpui.bridge

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The activity's state for `NativeBridge.nativeConfig`: little-endian 32-bit words in the order
 * the Rust side's `HostConfig::decode` reads them. Version first, so mismatched builds refuse
 * the record rather than misread it.
 */
class ConfigWriter {
    val buffer: ByteBuffer = ByteBuffer.allocateDirect(WORDS * 4).order(ByteOrder.LITTLE_ENDIAN)

    var density = 1f
    var fontScale = 1f
    var widthPx = 0
    var heightPx = 0
    val safeArea = FloatArray(4)
    val ime = FloatArray(4)
    var night = false
    var refreshHz = 60f
    var maxRefreshHz = 60f
    var touchSlopPx = 8f
    var doubleTapMs = 300
    var longPressMs = 400
    var minFlingPxPerS = 50f
    var scrollFriction = 0.015f
    var xdpi = 160f
    var sdkInt = 31

    /** Writes the record; [safeArea] and [ime] are top, right, bottom, left in pixels. */
    fun write(): ByteBuffer {
        buffer.clear()
        buffer.putInt(VERSION)
        buffer.putFloat(density)
        buffer.putFloat(fontScale)
        buffer.putInt(widthPx)
        buffer.putInt(heightPx)
        safeArea.forEach(buffer::putFloat)
        ime.forEach(buffer::putFloat)
        buffer.putInt(if (night) 1 else 0)
        buffer.putFloat(refreshHz)
        buffer.putFloat(maxRefreshHz)
        buffer.putFloat(touchSlopPx)
        buffer.putInt(doubleTapMs)
        buffer.putInt(longPressMs)
        buffer.putFloat(minFlingPxPerS)
        buffer.putFloat(scrollFriction)
        buffer.putFloat(xdpi)
        buffer.putInt(sdkInt)
        buffer.flip()
        return buffer
    }

    companion object {
        const val VERSION = 1
        const val WORDS = 23
    }
}
