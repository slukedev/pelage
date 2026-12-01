package dev.sluke.nativegpui.menus

import android.view.KeyEvent
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.KeyModifier
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class MenusTest {
    private fun item(title: String, vararg submenu: BatchMenuEntry, key: String = "", modifiers: Int = 0, enabled: Boolean = true) =
        BatchMenuEntry.Item(title, "", enabled, false, 0, false, 0, "", key, modifiers, submenu.toList())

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
    fun commandStandsForCtrlInTheMetaState() {
        assertEquals(KeyEvent.META_CTRL_ON, KeyShortcuts.metaState(KeyModifier.PLATFORM))
        assertEquals(
            KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON,
            KeyShortcuts.metaState(KeyModifier.PLATFORM or KeyModifier.SHIFT),
        )
    }

    @Test
    fun aMenuWithoutRowsListsNoGroup() {
        assertEquals(0, KeyShortcuts.groups(listOf(item("File"))).size)
    }
}
