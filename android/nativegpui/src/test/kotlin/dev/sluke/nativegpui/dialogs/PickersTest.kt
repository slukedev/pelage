package dev.sluke.nativegpui.dialogs

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class PickersTest {
    @Test
    fun displayNamesLoseSeparatorsControlsAndLeadingDots() {
        assertEquals("etcpasswd", Pickers.safeName("../etc/passwd"))
        assertEquals("profile", Pickers.safeName(" .profile"))
        assertEquals("ab", Pickers.safeName("a\u0000b"))
        assertEquals("document", Pickers.safeName(null))
        assertEquals("document", Pickers.safeName("..."))
        assertEquals(128, Pickers.safeName("x".repeat(400)).length)
    }

    @Test
    fun withNoTypesEveryDocumentIsOffered() {
        assertEquals(listOf("*/*"), Pickers.mimeTypes(emptyList()))
        assertEquals(listOf("image/png"), Pickers.mimeTypes(listOf("image/png", "image/png")))
    }
}
