package dev.sluke.nativegpui.host

import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.bridge.ScrollAxis
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

private fun golden(name: String): ByteBuffer {
    val dir = File(System.getProperty("ng.goldenDir") ?: "src/test/resources/batch-golden")
    val bytes = File(dir, name).readBytes()
    return ByteBuffer.allocateDirect(bytes.size).order(ByteOrder.LITTLE_ENDIAN).apply {
        put(bytes)
        flip()
    }
}

class ControlHostTest {
    private val sent = mutableListOf<Int>()
    private val host = ControlHost { _, length -> sent += length }

    @Test
    fun aFrameBuildsTheTreeItDescribes() {
        host.apply(golden("frame-basic.bin"))
        // Node 2 was moved to the root and node 3 came and went in the same frame.
        assertEquals(listOf(1L, 2L), host.roots.map { it.id })
        val button = host.roots[1]
        assertEquals(0f, button.x)
        assertEquals(120.5f, button.width)
        assertEquals(0.5f, button.alpha)
        assertEquals(1f, button.z)
        assertEquals("Save", button.string(Prop.TITLE))
        assertEquals(true, button.bool(Prop.ENABLED, false))
        assertTrue(host.roots[0].children.isEmpty())
    }

    @Test
    fun aMalformedBatchLeavesTheTreeAsItWas() {
        host.apply(golden("frame-basic.bin"))
        val before = host.roots.toList()
        val truncated = golden("frame-basic.bin")
        truncated.limit(truncated.limit() - 1)
        host.apply(truncated)
        assertEquals(before.size, host.roots.size)
        before.zip(host.roots).forEach { (was, now) -> assertSame(was, now) }
        assertEquals("Save", host.roots[1].string(Prop.TITLE))
    }

    @Test
    fun scrollAreasAnswerForThePointsInsideThem() {
        host.apply(golden("a11y-scroll.bin"))
        assertEquals(ScrollAxis.VERTICAL, host.scrollAxesAt(10f, 200f))
        assertEquals(ScrollAxis.VERTICAL or ScrollAxis.HORIZONTAL, host.scrollAxesAt(10f, 50f))
        assertEquals(0, host.scrollAxesAt(10f, 90f))
        assertEquals(0, host.scrollAxesAt(-1f, 200f))
    }

    @Test
    fun anEventIsSentAtOnceAndTheWriterIsReused() {
        host.apply(golden("frame-basic.bin"))
        host.sendBool(host.roots[1], true)
        host.sendBool(host.roots[1], false)
        assertEquals(listOf(16 + 16, 16 + 16), sent)
    }

    @Test
    fun metricsPackWidthHighAndHeightLowIn64ths() {
        val packed = Metrics.pack(52f, 48f)
        assertEquals(52 * 64L, packed shr 32)
        assertEquals(48 * 64L, packed and 0xffffffffL)
    }
}
