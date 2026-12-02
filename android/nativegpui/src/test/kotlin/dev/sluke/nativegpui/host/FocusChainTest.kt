package dev.sluke.nativegpui.host

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

class FocusChainTest {
    private val links = mapOf(1L to 2L, 2L to 3L, 3L to 4L)

    @Test
    fun nextIsTheLinkedFieldWhenItCanTakeFocus() {
        assertEquals(2L, FocusChain.next(1L, links) { true })
    }

    @Test
    fun aHiddenFieldIsPassedOver() {
        assertEquals(3L, FocusChain.next(1L, links) { it != 2L })
    }

    @Test
    fun theChainEndsWhenNoLaterFieldCanTakeFocus() {
        assertNull(FocusChain.next(1L, links) { it == 1L })
        assertNull(FocusChain.next(4L, links) { true })
    }

    @Test
    fun aLoopOfUnavailableFieldsEnds() {
        val loop = mapOf(1L to 2L, 2L to 3L, 3L to 2L)
        assertNull(FocusChain.next(1L, loop) { false })
        assertNull(FocusChain.next(1L, mapOf(1L to 1L)) { true })
    }
}
