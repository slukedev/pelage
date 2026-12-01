package dev.sluke.nativegpui.menus

import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.KeyModifier

/**
 * The app's menu commands as hardware keyboard shortcuts: the key commands node holds one item
 * per menu with its chorded rows below it. A chord GPUI left unhandled is matched here; Meta+/
 * lists the rows under their menus. Ctrl stands for the Mac's Command.
 */
internal object KeyShortcuts {
    /** The depth-first index of the enabled row [event] presses, or null. */
    fun find(entries: List<BatchMenuEntry>, event: KeyEvent): Int? {
        var index = 0
        for (menu in entries) {
            index++
            val item = menu as? BatchMenuEntry.Item ?: continue
            for (row in item.submenu) {
                val at = index++
                val chord = row as? BatchMenuEntry.Item ?: continue
                if (chord.enabled && matches(chord, event)) return at
            }
        }
        return null
    }

    /** The rows for the Keyboard Shortcuts helper, one group per menu. */
    fun groups(entries: List<BatchMenuEntry>): List<KeyboardShortcutGroup> =
        entries.mapNotNull { menu ->
            val item = menu as? BatchMenuEntry.Item ?: return@mapNotNull null
            val rows = item.submenu.mapNotNull { row ->
                val chord = row as? BatchMenuEntry.Item ?: return@mapNotNull null
                val code = keyCode(chord.keyEquivalent)
                if (code == KeyEvent.KEYCODE_UNKNOWN) return@mapNotNull null
                KeyboardShortcutInfo(chord.title, code, metaState(chord.keyModifiers))
            }
            if (rows.isEmpty()) null else KeyboardShortcutGroup(item.title, rows)
        }

    private fun matches(chord: BatchMenuEntry.Item, event: KeyEvent): Boolean {
        if (keyCode(chord.keyEquivalent) != event.keyCode) return false
        val modifiers = chord.keyModifiers
        val ctrl = modifiers and (KeyModifier.CONTROL or KeyModifier.PLATFORM) != 0
        return ctrl == event.isCtrlPressed &&
            (modifiers and KeyModifier.SHIFT != 0) == event.isShiftPressed &&
            (modifiers and KeyModifier.ALT != 0) == event.isAltPressed
    }

    fun metaState(modifiers: Int): Int {
        var meta = 0
        if (modifiers and (KeyModifier.CONTROL or KeyModifier.PLATFORM) != 0) meta = meta or KeyEvent.META_CTRL_ON
        if (modifiers and KeyModifier.SHIFT != 0) meta = meta or KeyEvent.META_SHIFT_ON
        if (modifiers and KeyModifier.ALT != 0) meta = meta or KeyEvent.META_ALT_ON
        return meta
    }

    /** GPUI's key names (`a`, `enter`, `f5`, `,`) as Android key codes. */
    fun keyCode(key: String): Int {
        if (key.length == 1) {
            val c = key[0].lowercaseChar()
            when (c) {
                in 'a'..'z' -> return KeyEvent.KEYCODE_A + (c - 'a')
                in '0'..'9' -> return KeyEvent.KEYCODE_0 + (c - '0')
            }
            return PUNCTUATION[c] ?: KeyEvent.KEYCODE_UNKNOWN
        }
        if (key.length in 2..3 && key[0] == 'f') {
            val n = key.substring(1).toIntOrNull()
            if (n != null && n in 1..12) return KeyEvent.KEYCODE_F1 + n - 1
        }
        return NAMED[key] ?: KeyEvent.KEYCODE_UNKNOWN
    }

    private val PUNCTUATION = mapOf(
        ',' to KeyEvent.KEYCODE_COMMA,
        '.' to KeyEvent.KEYCODE_PERIOD,
        '/' to KeyEvent.KEYCODE_SLASH,
        ';' to KeyEvent.KEYCODE_SEMICOLON,
        '\'' to KeyEvent.KEYCODE_APOSTROPHE,
        '[' to KeyEvent.KEYCODE_LEFT_BRACKET,
        ']' to KeyEvent.KEYCODE_RIGHT_BRACKET,
        '\\' to KeyEvent.KEYCODE_BACKSLASH,
        '-' to KeyEvent.KEYCODE_MINUS,
        '=' to KeyEvent.KEYCODE_EQUALS,
        '`' to KeyEvent.KEYCODE_GRAVE,
    )

    private val NAMED = mapOf(
        "enter" to KeyEvent.KEYCODE_ENTER,
        "escape" to KeyEvent.KEYCODE_ESCAPE,
        "backspace" to KeyEvent.KEYCODE_DEL,
        "delete" to KeyEvent.KEYCODE_FORWARD_DEL,
        "tab" to KeyEvent.KEYCODE_TAB,
        "space" to KeyEvent.KEYCODE_SPACE,
        "up" to KeyEvent.KEYCODE_DPAD_UP,
        "down" to KeyEvent.KEYCODE_DPAD_DOWN,
        "left" to KeyEvent.KEYCODE_DPAD_LEFT,
        "right" to KeyEvent.KEYCODE_DPAD_RIGHT,
        "home" to KeyEvent.KEYCODE_MOVE_HOME,
        "end" to KeyEvent.KEYCODE_MOVE_END,
        "pageup" to KeyEvent.KEYCODE_PAGE_UP,
        "pagedown" to KeyEvent.KEYCODE_PAGE_DOWN,
    )
}
