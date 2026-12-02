package dev.sluke.nativegpui.bridge

/**
 * What a paste hands GPUI from a clip item. Only the item's own text: `coerceToText` would open a
 * content URI and read the whole stream on the UI thread, which can stall on a slow provider or
 * run out of memory on a large file.
 */
object PasteText {
    /** About a novel's worth; a larger paste is cut at a code point boundary. */
    const val MAX_CHARS = 1 shl 20

    fun of(text: CharSequence?): String? {
        if (text == null) return null
        if (text.length <= MAX_CHARS) return text.toString()
        val end = if (Character.isHighSurrogate(text[MAX_CHARS - 1])) MAX_CHARS - 1 else MAX_CHARS
        return text.subSequence(0, end).toString()
    }
}
