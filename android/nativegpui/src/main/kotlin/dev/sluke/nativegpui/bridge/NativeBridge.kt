package dev.sluke.nativegpui.bridge

import android.view.Surface
import dev.sluke.nativegpui.NativeGpuiActivity
import java.nio.ByteBuffer

/**
 * The native methods of the app's Rust library. They are bound with RegisterNatives in the
 * library's JNI_OnLoad, and every one runs on the UI thread.
 */
object NativeBridge {
    /** Must equal the Rust side's `PROTOCOL_VERSION`; [nativeInit] returns 0 for any other. */
    const val PROTOCOL_VERSION = 1

    /** Registers [activity] and returns its handle, or 0 when the library refuses it. */
    @JvmStatic external fun nativeInit(activity: NativeGpuiActivity, protocol: Int): Long

    @JvmStatic external fun nativeStart(handle: Long)

    /** The surface view's surface and its size in pixels, or null once it is destroyed. */
    @JvmStatic external fun nativeSurface(handle: Long, surface: Surface?, widthPx: Int, heightPx: Int)

    /** A [ConfigWriter] record: density, insets, night mode, refresh rates, gesture tuning. */
    @JvmStatic external fun nativeConfig(handle: Long, config: ByteBuffer)

    /** A [dev.sluke.nativegpui.theme.ThemeWriter] record: the system's look and colour scheme. */
    @JvmStatic external fun nativeTheme(record: ByteBuffer, length: Int)

    /** One Choreographer frame. Returns the control layer's batch, or null when nothing changed. */
    @JvmStatic external fun nativeFrame(handle: Long, frameNanos: Long): ByteBuffer?

    @JvmStatic external fun nativeFollow(handle: Long, frameNanos: Long): ByteBuffer?

    /** A pointer batch as [dev.sluke.nativegpui.surface.PointerWriter] packs it. */
    @JvmStatic external fun nativeTouch(handle: Long, samples: FloatArray, count: Int, meta: LongArray)

    /** A hardware key; returns whether GPUI handled it. `action` is 0 for down, 1 for up. */
    @JvmStatic external fun nativeKey(
        handle: Long,
        action: Int,
        keyCode: Int,
        meta: Int,
        unicode: Int,
        repeat: Int,
    ): Boolean

    @JvmStatic external fun nativeEvent(
        handle: Long,
        key: Long,
        instance: Int,
        channel: Int,
        kind: Int,
        l: Long,
        d: Double,
        s: String?,
    )

    /** Hosted controls' events, encoded into one buffer per input dispatch. */
    @JvmStatic external fun nativeEvents(handle: Long, events: ByteBuffer, length: Int)

    @JvmStatic external fun nativeIme(handle: Long, op: Int, a: Int, b: Int, text: String?): String?

    @JvmStatic external fun nativeBack(handle: Long)

    /** Draws the window again in full and logs once that frame is presented (debuggable apps). */
    @JvmStatic external fun nativeRedraw(handle: Long)

    @JvmStatic external fun nativeLifecycle(handle: Long, phase: Int)

    @JvmStatic external fun nativeRelease(handle: Long)

    /** Lifecycle phases for [nativeLifecycle]. */
    const val STARTED = 0
    const val RESUMED = 1
    const val PAUSED = 2
    const val STOPPED = 3
    const val TRIM_MEMORY = 4
    const val FINISHING = 5
}
