package dev.sluke.nativegpui.surface

import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class GpuiSurfaceViewTest {
    @Test
    fun aTouchThatStaysWithinTheSlopIsATap() {
        assertTrue(GpuiSurfaceView.isTap(0f, 0f, 8))
        assertTrue(GpuiSurfaceView.isTap(-8f, 0f, 8))
        assertTrue(GpuiSurfaceView.isTap(5f, 6f, 8))
    }

    @Test
    fun aTouchThatMovedPastTheSlopIsADragThatKeepsFocusWhereItWas() {
        assertFalse(GpuiSurfaceView.isTap(0f, -9f, 8))
        assertFalse(GpuiSurfaceView.isTap(6f, 6f, 8))
        assertFalse(GpuiSurfaceView.isTap(0f, 790f, 8))
    }
}
