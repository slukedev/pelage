package dev.sluke.nativegpui

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class DebugLogTest {
    @Test
    fun aReleaseBuildNeverFormatsTheMessage() {
        var formatted = 0
        DebugLog.enabled = false
        repeat(3) { DebugLog.d("test") { formatted++; "frame" } }
        assertEquals(0, formatted)
        DebugLog.enabled = true
        DebugLog.d("test") { formatted++; "frame" }
        DebugLog.enabled = false
        assertEquals(1, formatted)
    }
}
