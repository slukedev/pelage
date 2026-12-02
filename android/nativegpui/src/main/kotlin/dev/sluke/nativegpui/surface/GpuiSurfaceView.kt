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
import android.view.ViewConfiguration
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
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

    /** GPUI has a focused text input, so the input method may connect. */
    private var textInput = false
    private var connection: GpuiInputConnection? = null
    private var showWanted = false
    private var lastTouchUp = 0L
    private var downX = 0f
    private var downY = 0f
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val inputMethods get() = context.getSystemService(InputMethodManager::class.java)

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
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            downX = event.x
            downY = event.y
        }
        if (event.actionMasked == MotionEvent.ACTION_UP) {
            // A tap takes focus from a hosted field; a scroll leaves the field and its keyboard.
            if (isTap(event.x - downX, event.y - downY, touchSlop)) requestFocus()
            lastTouchUp = event.eventTime
            // A tap may have moved GPUI's caret; the input method hears of it after GPUI runs.
            if (connection != null) post { connection?.reportSelection() }
        }
        return send(event)
    }

    override fun onCheckIsTextEditor(): Boolean = textInput

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        if (!textInput) return null
        val created = GpuiInputConnection(this, ::ime)
        if (!created.describe(outAttrs)) return null
        connection = created
        return created
    }

    private fun ime(op: Int, a: Int, b: Int, text: String?): String? {
        val handle = handle()
        return if (handle == 0L) null else NativeBridge.nativeIme(handle, op, a, b, text)
    }

    /**
     * GPUI's soft keyboard requests and focus changes, acted on after the Rust call that made
     * them returns: the input method calls back into GPUI as it connects.
     */
    fun textInput(op: Int) {
        post {
            when (op) {
                TEXT_INPUT_SHOW -> {
                    showWanted = true
                    if (textInput) showKeyboard()
                }
                TEXT_INPUT_HIDE -> {
                    showWanted = false
                    inputMethods?.hideSoftInputFromWindow(windowToken, 0)
                }
                TEXT_INPUT_FOCUSED -> {
                    textInput = true
                    inputMethods?.restartInput(this)
                    val tapped = android.os.SystemClock.uptimeMillis() - lastTouchUp < TAP_TO_FOCUS_MS
                    if (showWanted || tapped) showKeyboard()
                }
                TEXT_INPUT_BLURRED -> {
                    textInput = false
                    showWanted = false
                    connection = null
                    inputMethods?.restartInput(this)
                    inputMethods?.hideSoftInputFromWindow(windowToken, 0)
                }
                TEXT_INPUT_CHANGED -> connection?.reportSelection()
            }
        }
    }

    private fun showKeyboard() {
        showWanted = false
        if (!hasFocus()) requestFocus()
        inputMethods?.showSoftInput(this, 0)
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

    companion object {
        /** What a key types depends on shift and caps lock only; Ctrl and Alt are GPUI's. */
        private const val TYPING_META = KeyEvent.META_SHIFT_MASK or KeyEvent.META_CAPS_LOCK_ON

        /** Whether a touch that moved by (`dx`, `dy`) px stayed within `slop` of its down: a tap. */
        internal fun isTap(dx: Float, dy: Float, slop: Int): Boolean = dx * dx + dy * dy <= slop.toFloat() * slop

        /** A text input focused this soon after a tap was focused by it, so the keyboard shows. */
        private const val TAP_TO_FOCUS_MS = 600L

        // `crates/gpui-android/src/android/window.rs`'s text input ops.
        const val TEXT_INPUT_SHOW = 0
        const val TEXT_INPUT_HIDE = 1
        const val TEXT_INPUT_FOCUSED = 2
        const val TEXT_INPUT_BLURRED = 3
        const val TEXT_INPUT_CHANGED = 4
    }
}
