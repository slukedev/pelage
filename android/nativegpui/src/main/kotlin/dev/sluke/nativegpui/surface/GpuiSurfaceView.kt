package dev.sluke.nativegpui.surface

import android.annotation.SuppressLint
import android.content.Context
import android.os.Build
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import dev.sluke.nativegpui.bridge.NativeBridge

/**
 * GPUI's surface. Its Vulkan or GL swapchain is created on [surfaceChanged] and dropped inside
 * [surfaceDestroyed], before Android releases the native window. Touches, mouse events and
 * hardware keys go to GPUI; keys GPUI leaves alone go on to the system.
 */
@SuppressLint("ViewConstructor")
class GpuiSurfaceView(context: Context, private val handle: () -> Long) :
    SurfaceView(context), SurfaceHolder.Callback {
    private val pointers = PointerWriter()

    init {
        holder.addCallback(this)
        isFocusable = true
        isFocusableInTouchMode = true
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        val handle = handle()
        if (handle != 0L) NativeBridge.nativeSurface(handle, holder.surface, width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        val handle = handle()
        if (handle != 0L) NativeBridge.nativeSurface(handle, null, 0, 0)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) requestFocus()
        return send(event)
    }

    /** A stream the root layout took from a hosted control; it continues in GPUI. */
    fun forward(event: MotionEvent) {
        send(event)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.isFromSource(InputDevice.SOURCE_CLASS_POINTER) && send(event)) return true
        return super.onGenericMotionEvent(event)
    }

    private fun send(event: MotionEvent): Boolean {
        val handle = handle()
        if (handle == 0L || !pointers.write(event)) return false
        NativeBridge.nativeTouch(handle, pointers.samples, pointers.count, pointers.meta)
        return true
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        key(event, 0) || super.onKeyDown(keyCode, event)

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean =
        key(event, 1) || super.onKeyUp(keyCode, event)

    private fun key(event: KeyEvent, action: Int): Boolean {
        val handle = handle()
        if (handle == 0L || event.keyCode == KeyEvent.KEYCODE_BACK || event.isSystem && !event.isCtrlPressed) {
            return false
        }
        val typed = event.getUnicodeChar(event.metaState and TYPING_META)
        return NativeBridge.nativeKey(handle, action, event.keyCode, event.metaState, typed, event.repeatCount)
    }

    /**
     * Votes for the display's top rate while GPUI animates or a finger is down, and withdraws
     * the vote at rest so the display can fall back to its idle rate.
     */
    fun setHighFrameRate(high: Boolean, maxHz: Float) {
        val surface = holder.surface
        if (surface.isValid) {
            surface.setFrameRate(
                if (high) maxHz else 0f,
                Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS,
            )
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            requestedFrameRate =
                if (high) View.REQUESTED_FRAME_RATE_CATEGORY_HIGH
                else View.REQUESTED_FRAME_RATE_CATEGORY_NO_PREFERENCE
        }
    }

    private companion object {
        /** What a key types depends on shift and caps lock only; Ctrl and Alt are GPUI's. */
        const val TYPING_META = KeyEvent.META_SHIFT_MASK or KeyEvent.META_CAPS_LOCK_ON
    }
}
