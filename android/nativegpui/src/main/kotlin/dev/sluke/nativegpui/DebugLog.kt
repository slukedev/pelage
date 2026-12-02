package dev.sluke.nativegpui

import android.os.Trace
import android.util.Log

/**
 * Diagnostics for debuggable apps only. R8 keeps `Log.d`, so an ungated call would format its
 * message and write to logcat on every frame of a release build; here a release build pays one
 * boolean check and never builds the message.
 */
internal object DebugLog {
    /** Set from the app's `FLAG_DEBUGGABLE` when the activity starts. */
    @Volatile
    var enabled = false

    inline fun d(tag: String, message: () -> String) {
        if (enabled) Log.d(tag, message())
    }

    /** Runs [block] as a named section of a system trace (Perfetto, systrace). */
    inline fun <T> trace(section: String, block: () -> T): T {
        if (!enabled) return block()
        Trace.beginSection(section)
        try {
            return block()
        } finally {
            Trace.endSection()
        }
    }
}
