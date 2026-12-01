package dev.sluke.nativegpui.host

import android.view.Choreographer

/**
 * Frames on request only: one Choreographer callback per [request], none while GPUI is idle.
 * A request made during input dispatch runs in the same vsync's animation phase, so touch to
 * pixels is one frame. The control layer moves this into Compose's frame clock.
 */
class FrameDriver(private val onFrame: (frameNanos: Long) -> Unit) : Choreographer.FrameCallback {
    private var posted = false
    private var released = false

    fun request() {
        if (posted || released) return
        posted = true
        Choreographer.getInstance().postFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        posted = false
        if (!released) onFrame(frameTimeNanos)
    }

    fun release() {
        released = true
        if (posted) Choreographer.getInstance().removeFrameCallback(this)
        posted = false
    }
}
