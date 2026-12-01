package dev.sluke.nativegpui.surface

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class GpuiInputConnectionTest {
    @Test
    fun codePointDeletesCountSurrogatePairsAsOne() {
        assertEquals(2, GpuiInputConnection.unitsOfLastCodePoints("a😀", 1))
        assertEquals(3, GpuiInputConnection.unitsOfLastCodePoints("a😀", 2))
        assertEquals(3, GpuiInputConnection.unitsOfFirstCodePoints("😀b", 2))
    }

    @Test
    fun codePointDeletesStopAtTheTextsEnds() {
        assertEquals(1, GpuiInputConnection.unitsOfLastCodePoints("a", 5))
        assertEquals(0, GpuiInputConnection.unitsOfFirstCodePoints("", 3))
    }
}
