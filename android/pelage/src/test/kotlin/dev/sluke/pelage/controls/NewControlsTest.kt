package dev.sluke.pelage.controls

import androidx.compose.ui.graphics.Color
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.bridge.PropType
import dev.sluke.pelage.bridge.propTypeOf
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** The text view, tabs and link: their pure parts and their wire entries. */
class NewControlsTest {
    @Test
    fun aTextViewShowsBetweenOneAndFortyLines() {
        assertEquals(1, TextViews.lines(0))
        assertEquals(6, TextViews.lines(6))
        assertEquals(40, TextViews.lines(400))
    }

    @Test
    fun anOutOfRangeTabFallsBackToTheFirst() {
        assertEquals(1, Tabs.selected(1, 3))
        assertEquals(0, Tabs.selected(-1, 3))
        assertEquals(0, Tabs.selected(3, 3))
    }

    @Test
    fun aTabTakesTapsOnlyWhenItAndItsRowAreEnabled() {
        val tabs = booleanArrayOf(true, false)
        assertTrue(Tabs.enabled(true, tabs, 0))
        assertFalse(Tabs.enabled(true, tabs, 1))
        assertTrue(Tabs.enabled(true, tabs, 2))
        assertTrue(Tabs.enabled(true, null, 0))
        assertFalse(Tabs.enabled(false, null, 0))
    }

    @Test
    fun aDisabledLinkIsDimmedAsMaterialDimsText() {
        val primary = Color(0xFF6750A4)
        assertEquals(primary, Links.ink(primary, true))
        assertEquals(0.38f, Links.ink(primary, false).alpha, 0.01f)
    }

    @Test
    fun theNewKindsAndTheLinesPropAreOnTheWire() {
        assertTrue(Kind.isKnown(Kind.TEXT_VIEW))
        assertTrue(Kind.isKnown(Kind.TABS))
        assertTrue(Kind.isKnown(Kind.LINK))
        assertEquals(PropType.I32, propTypeOf(Prop.LINES))
    }
}
