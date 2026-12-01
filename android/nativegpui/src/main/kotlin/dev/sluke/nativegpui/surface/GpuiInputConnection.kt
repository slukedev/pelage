package dev.sluke.nativegpui.surface

import android.os.Bundle
import android.text.TextUtils
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputMethodManager

/**
 * The input method's connection to GPUI's focused text input. Every edit goes straight to
 * GPUI's input handler through [ime] (`nativeIme`), in UTF-16 offsets as both sides count:
 * composing text is GPUI's marked text, commits replace it, and deletes around the caret replace
 * the ranges beside the selection. Key events (Enter, Delete, arrows) still reach the view, and
 * so GPUI's key bindings.
 *
 * [ime] returns null when no GPUI input is focused, which ends the connection's effect.
 */
class GpuiInputConnection(
    private val view: View,
    private val ime: (op: Int, a: Int, b: Int, text: String?) -> String?,
) : BaseInputConnection(view, false) {
    private var batch = 0

    override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence? = ime(TEXT_BEFORE, n, 0, null)

    override fun getTextAfterCursor(n: Int, flags: Int): CharSequence? = ime(TEXT_AFTER, n, 0, null)

    override fun getSelectedText(flags: Int): CharSequence? = ime(SELECTED_TEXT, 0, 0, null)?.ifEmpty { null }

    override fun getCursorCapsMode(reqModes: Int): Int {
        val before = ime(TEXT_BEFORE, CAPS_CONTEXT, 0, null) ?: return 0
        return TextUtils.getCapsMode(before, before.length, reqModes)
    }

    override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? = null

    override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean =
        edit(COMMIT, newCursorPosition, 0, text?.toString().orEmpty())

    override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean =
        edit(SET_COMPOSING, newCursorPosition, 0, text?.toString().orEmpty())

    override fun setComposingRegion(start: Int, end: Int): Boolean = edit(SET_COMPOSING_REGION, start, end, null)

    override fun finishComposingText(): Boolean = edit(FINISH_COMPOSING, 0, 0, null)

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean =
        edit(DELETE_SURROUNDING, beforeLength, afterLength, null)

    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
        val before = ime(TEXT_BEFORE, beforeLength * 2, 0, null).orEmpty()
        val after = ime(TEXT_AFTER, afterLength * 2, 0, null).orEmpty()
        return edit(DELETE_SURROUNDING, unitsOfLastCodePoints(before, beforeLength), unitsOfFirstCodePoints(after, afterLength), null)
    }

    override fun setSelection(start: Int, end: Int): Boolean = edit(SET_SELECTION, start, end, null)

    /** Enter, as a hardware keyboard would send it; GPUI's bindings decide what it does. */
    override fun performEditorAction(editorAction: Int): Boolean {
        sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER))
        return true
    }

    override fun performPrivateCommand(action: String?, data: Bundle?): Boolean = false

    override fun beginBatchEdit(): Boolean {
        batch++
        return true
    }

    override fun endBatchEdit(): Boolean {
        if (batch > 0) batch--
        if (batch == 0) reportSelection()
        return batch > 0
    }

    override fun closeConnection() {
        batch = 0
        super.closeConnection()
    }

    private fun edit(op: Int, a: Int, b: Int, text: String?): Boolean {
        val done = ime(op, a, b, text) != null
        if (done && batch == 0) reportSelection()
        return done
    }

    /** Tells the input method where the selection and composition now are. */
    fun reportSelection() {
        val state = ime(STATE, 0, 0, null)?.split(' ')?.mapNotNull { it.toIntOrNull() } ?: return
        if (state.size != 4) return
        val manager = view.context.getSystemService(InputMethodManager::class.java) ?: return
        manager.updateSelection(view, state[0], state[1], state[2], state[3])
    }

    /** Fills [outAttrs] for a plain text input with the current selection; false without one. */
    fun describe(outAttrs: EditorInfo): Boolean {
        val state = ime(STATE, 0, 0, null)?.split(' ')?.mapNotNull { it.toIntOrNull() } ?: return false
        outAttrs.inputType = EditorInfo.TYPE_CLASS_TEXT or
            EditorInfo.TYPE_TEXT_FLAG_CAP_SENTENCES or
            EditorInfo.TYPE_TEXT_FLAG_AUTO_CORRECT
        outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI
        if (state.size == 4) {
            outAttrs.initialSelStart = state[0]
            outAttrs.initialSelEnd = state[1]
        }
        return true
    }

    companion object {
        // `crates/gpui-android/src/ime.rs`'s op codes.
        const val HAS_INPUT = 0
        const val TEXT_BEFORE = 1
        const val TEXT_AFTER = 2
        const val SELECTED_TEXT = 3
        const val STATE = 4
        const val COMMIT = 5
        const val SET_COMPOSING = 6
        const val SET_COMPOSING_REGION = 7
        const val FINISH_COMPOSING = 8
        const val DELETE_SURROUNDING = 9
        const val SET_SELECTION = 10

        /** Enough text before the caret to tell whether a sentence starts there. */
        private const val CAPS_CONTEXT = 64

        internal fun unitsOfLastCodePoints(text: String, count: Int): Int {
            var units = 0
            var points = 0
            var at = text.length
            while (at > 0 && points < count) {
                val c = Character.codePointBefore(text, at)
                val size = Character.charCount(c)
                at -= size
                units += size
                points++
            }
            return units
        }

        internal fun unitsOfFirstCodePoints(text: String, count: Int): Int {
            var units = 0
            var points = 0
            while (units < text.length && points < count) {
                units += Character.charCount(text.codePointAt(units))
                points++
            }
            return units
        }
    }
}
