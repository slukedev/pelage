package dev.sluke.nativegpui.menus

import android.view.KeyEvent
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.KeyModifier
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class MenusTest {
    private fun item(title: String, vararg submenu: BatchMenuEntry, key: String = "", modifiers: Int = 0) =
        BatchMenuEntry.Item(title, "", true, false, 0, false, 0, "", key, modifiers, submenu.toList())

    @Test
    fun rowsAreNumberedDepthFirstWithSeparatorsAndSubmenusCounted() {
        val rows = indexMenu(
            listOf(
                item("Reply"),
                item("Move to", item("Work"), item("Travel")),
                BatchMenuEntry.Separator,
                item("Delete"),
            ),
        )
        assertEquals(listOf(0, 1, 4, 5), rows.map { it.index })
        assertEquals(listOf(2, 3), rows[1].children.map { it.index })
    }

    @Test
    fun separatorsSplitGroupsAndViewRowsAreNotShown() {
        val groups = menuGroups(
            indexMenu(
                listOf(
                    item("A"),
                    BatchMenuEntry.View,
                    BatchMenuEntry.Separator,
                    BatchMenuEntry.Separator,
                    item("B"),
                ),
            ),
        )
        assertEquals(listOf(listOf(0), listOf(4)), groups.map { group -> group.map { it.index } })
    }

    @Test
    fun keyNamesMapToAndroidKeyCodes() {
        assertEquals(KeyEvent.KEYCODE_N, KeyShortcuts.keyCode("n"))
        assertEquals(KeyEvent.KEYCODE_7, KeyShortcuts.keyCode("7"))
        assertEquals(KeyEvent.KEYCODE_F5, KeyShortcuts.keyCode("f5"))
        assertEquals(KeyEvent.KEYCODE_COMMA, KeyShortcuts.keyCode(","))
        assertEquals(KeyEvent.KEYCODE_ENTER, KeyShortcuts.keyCode("enter"))
        assertEquals(KeyEvent.KEYCODE_UNKNOWN, KeyShortcuts.keyCode("hyper"))
    }

    @Test
    fun commandStandsForCtrlInLabelsAndMetaState() {
        assertEquals("Ctrl+Shift+S", shortcutLabel("s", KeyModifier.PLATFORM or KeyModifier.SHIFT))
        assertEquals(KeyEvent.META_CTRL_ON, KeyShortcuts.metaState(KeyModifier.PLATFORM))
    }
}
