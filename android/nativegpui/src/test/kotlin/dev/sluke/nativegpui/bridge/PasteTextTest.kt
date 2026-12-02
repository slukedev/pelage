package dev.sluke.nativegpui.bridge

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

class PasteTextTest {
    @Test
    fun shortTextPastesWhole() {
        assertEquals("hello", PasteText.of("hello"))
        assertNull(PasteText.of(null))
    }

    @Test
    fun aHugePasteIsCutToTheCap() {
        val pasted = PasteText.of("a".repeat(PasteText.MAX_CHARS + 10))
        assertEquals(PasteText.MAX_CHARS, pasted?.length)
    }

    @Test
    fun theCutNeverSplitsASurrogatePair() {
        val text = "a".repeat(PasteText.MAX_CHARS - 1) + "😀" + "end"
        val pasted = PasteText.of(text)!!
        assertEquals(PasteText.MAX_CHARS - 1, pasted.length)
        assertEquals('a', pasted.last())
    }
}
