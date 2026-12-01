package dev.sluke.nativegpui.host

import java.nio.ByteBuffer
import kotlinx.coroutines.channels.Channel

/**
 * Frames on request only, inside Compose's frame clock: the [ControlLayer] awaits a [request],
 * then runs [frame] in `withFrameNanos`, before recomposition and layout of the same vsync. GPUI
 * draws there and its control batch is applied there, so Compose places this frame's controls at
 * this frame's content. Nothing is scheduled while GPUI is idle. A request made during input
 * dispatch runs in the same vsync, so touch to pixels is one frame.
 */
class FrameDriver(private val onFrame: (frameNanos: Long) -> ByteBuffer?) {
    private val requests = Channel<Unit>(Channel.CONFLATED)
    private var released = false

    fun request() {
        if (!released) requests.trySend(Unit)
    }

    suspend fun awaitRequest() {
        requests.receive()
    }

    /** GPUI's frame; returns the control batch to apply, or null. */
    fun frame(frameNanos: Long): ByteBuffer? = if (released) null else onFrame(frameNanos)

    fun release() {
        released = true
    }
}
