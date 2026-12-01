package dev.sluke.nativegpui

import android.annotation.SuppressLint
import android.content.Context
import android.util.Log
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.widget.FrameLayout
import dev.sluke.nativegpui.bridge.ScrollAxis
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.ControlLayer
import dev.sluke.nativegpui.surface.GpuiSurfaceView
import kotlin.math.abs

/**
 * The activity's root: GPUI's surface at the bottom, the control layer above it, and the touch
 * arbitration between them. A touch that lands on a hosted control goes to it; a touch anywhere
 * else falls through to GPUI. Once a drag that started on a control inside a GPUI scroll area
 * passes the touch slop along an axis that area scrolls, it becomes GPUI's: the control gets a
 * cancel and GPUI gets the stream from its original down, the way a ScrollView steals a drag
 * from a Button.
 */
@SuppressLint("ViewConstructor")
class NativeGpuiLayout(
    context: Context,
    private val surface: GpuiSurfaceView,
    private val controls: ControlLayer,
    private val host: ControlHost,
) : FrameLayout(context) {
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private var downX = 0f
    private var downY = 0f
    private var downTime = 0L
    private var stolen = false

    /**
     * Arbitration runs here rather than in onInterceptTouchEvent: Compose asks its parent not to
     * intercept as soon as a pointer input consumes movement, and that request must not stop GPUI
     * from taking a scroll.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                downTime = event.downTime
                stolen = false
            }
            MotionEvent.ACTION_MOVE -> if (!stolen && controls.tookDown && shouldSteal(event)) {
                stolen = true
                if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "drag stolen for GPUI")
                val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                super.dispatchTouchEvent(cancel)
                cancel.recycle()
                val down = syntheticDown(event)
                surface.forward(down)
                down.recycle()
            }
        }
        if (!stolen) {
            val handled = super.dispatchTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_DOWN && Log.isLoggable(TAG, Log.DEBUG)) {
                val density = resources.displayMetrics.density
                val axes = host.scrollAxesAt(downX / density, downY / density)
                Log.d(TAG, "touch down: control ${controls.tookDown}, handled $handled, scroll axes $axes, focus ${findFocus()?.javaClass?.simpleName}")
            }
            return handled
        }
        surface.forward(event)
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) stolen = false
        return true
    }

    private fun shouldSteal(event: MotionEvent): Boolean {
        val density = resources.displayMetrics.density
        val axes = host.scrollAxesAt(downX / density, downY / density) and
            host.ownDragAxesAt(downX / density, downY / density).inv()
        if (axes == 0) return false
        val dx = abs(event.x - downX)
        val dy = abs(event.y - downY)
        val vertical = axes and ScrollAxis.VERTICAL != 0 && dy > touchSlop && dy > dx
        val horizontal = axes and ScrollAxis.HORIZONTAL != 0 && dx > touchSlop && dx > dy
        return vertical || horizontal
    }

    /** The stream's down at its original place and time, for the pointer that is moving. */
    private fun syntheticDown(event: MotionEvent): MotionEvent {
        val properties = MotionEvent.PointerProperties().also { event.getPointerProperties(0, it) }
        val coords = MotionEvent.PointerCoords().also {
            event.getPointerCoords(0, it)
            it.x = downX
            it.y = downY
        }
        return MotionEvent.obtain(
            downTime, downTime, MotionEvent.ACTION_DOWN, 1, arrayOf(properties), arrayOf(coords),
            event.metaState, event.buttonState, 1f, 1f, event.deviceId, 0, event.source, event.flags,
        )
    }

    private companion object {
        const val TAG = "nativegpui"
    }
}
