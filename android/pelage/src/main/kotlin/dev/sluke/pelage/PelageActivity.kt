package dev.sluke.pelage

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentCallbacks2
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.os.PersistableBundle
import android.os.SystemClock
import android.system.Os
import android.util.Log
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.Menu
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityManager
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.annotation.Keep
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import dev.sluke.pelage.bridge.BatchMenuEntry
import dev.sluke.pelage.bridge.ConfigWriter
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.bridge.NativeBridge
import dev.sluke.pelage.bridge.PasteText
import dev.sluke.pelage.feedback.FeedbackMetrics
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlLayer
import dev.sluke.pelage.host.FrameDriver
import dev.sluke.pelage.host.Metrics
import dev.sluke.pelage.dialogs.Pickers
import dev.sluke.pelage.links.Links
import dev.sluke.pelage.menus.KeyShortcuts
import dev.sluke.pelage.navigation.NavigationFrame
import dev.sluke.pelage.services.Activations
import dev.sluke.pelage.services.AppServices
import dev.sluke.pelage.surface.GpuiSurfaceView
import dev.sluke.pelage.theme.ThemeFeed
import java.nio.ByteBuffer

/**
 * The one activity a Pelage app runs in. It loads the app's library (named by the
 * `dev.sluke.pelage.lib_name` meta-data), draws GPUI edge to edge on a SurfaceView, and
 * reports insets, configuration and lifecycle to it. Declare every `configChanges` value in the
 * manifest: rotation, resizing and night mode are handled in place, never by recreation.
 */
open class PelageActivity : ComponentActivity() {
    private var handle = 0L
    private lateinit var root: PelageLayout
    private lateinit var frame: NavigationFrame
    private lateinit var controlHost: ControlHost
    private lateinit var surfaceView: GpuiSurfaceView
    private lateinit var frameDriver: FrameDriver
    private val config = ConfigWriter()
    private var insets = WindowInsetsCompat.CONSUMED
    private val themeFeed = ThemeFeed(this) { record, length -> NativeBridge.nativeTheme(record, length) }
    private var themeStarted = false

    private val backCallback = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            if (handle != 0L) NativeBridge.nativeBack(handle)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Not activity's enableEdgeToEdge(): its configuration listener re-reads night mode from
        // the decor view's resources, which lag a handled uiMode change, and set the bar icons
        // back to the old appearance after every runtime switch.
        WindowCompat.enableEdgeToEdge(window)
        window.isNavigationBarContrastEnforced = false
        DebugLog.enabled = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        // Before the library loads and before the activity starts: Rust may ask for app info as
        // soon as it runs, and a result launcher must be registered before STARTED.
        AppServices.attach(this)
        // Kept until Rust listens: a tap on a notification or a link may have started the app. A
        // restored activity's intent was routed by the one before it.
        if (savedInstanceState == null) Activations.route(this, intent)
        applyDebugEnvironment()
        if (!loadLibrary()) {
            finish()
            return
        }
        handle = NativeBridge.nativeInit(this, NativeBridge.PROTOCOL_VERSION)
        if (handle == 0L) {
            Log.e(TAG, "the native library refused this activity; see the gpui log")
            finish()
            return
        }

        FeedbackMetrics.attach(this)
        frameDriver = FrameDriver { frameNanos ->
            if (handle != 0L) NativeBridge.nativeFrame(handle, frameNanos) else null
        }
        controlHost = ControlHost { events, length ->
            if (handle != 0L) NativeBridge.nativeEvents(handle, events, length)
        }
        controlHost.pickers = Pickers(this)
        surfaceView = GpuiSurfaceView(this) { handle }
        val controls = ControlLayer(this, controlHost, frameDriver)
        root = PelageLayout(this, surfaceView, controls, controlHost)
        root.addView(surfaceView, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        root.addView(controls, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        frame = NavigationFrame(this, root, controlHost) { pushConfig() }
        setContentView(frame)
        surfaceView.requestFocus()

        ViewCompat.setOnApplyWindowInsetsListener(frame) { _, windowInsets ->
            insets = windowInsets
            pushConfig()
            followAppearance()
            windowInsets
        }
        ViewCompat.setWindowInsetsAnimationCallback(
            frame,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onProgress(
                    windowInsets: WindowInsetsCompat,
                    running: List<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat {
                    insets = windowInsets
                    val started = SystemClock.uptimeMillis()
                    pushConfig()
                    val took = SystemClock.uptimeMillis() - started
                    if (took >= SLOW_INSETS_MS) DebugLog.d(TAG) { "insets animation step: $took ms" }
                    return windowInsets
                }
            },
        )
        onBackPressedDispatcher.addCallback(this, backCallback)
        followAppearance()
        pushConfig()
        themeFeed.start()
        themeStarted = true
        NativeBridge.nativeStart(handle)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (handle == 0L) return
        followAppearance()
        // The framework re-applies the theme's bar appearance while it dispatches this change
        // to the view tree, after this callback: set it again once that is done.
        window.decorView.post {
            followAppearance()
            DebugLog.d(TAG) { "system bars: settled, night ${isNight()}" }
        }
        pushConfig()
        themeFeed.push()
    }

    /**
     * A tap on a notification or a link goes to `pelage::system`. Debuggable builds only: an
     * intent with [REDRAW_EXTRA] draws GPUI again in full and logs once that frame is presented,
     * so the smoke can tell a frame the emulator lost from one never drawn.
     */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        Activations.route(this, intent)
        if (handle == 0L || applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
        if (intent.getBooleanExtra(REDRAW_EXTRA, false)) NativeBridge.nativeRedraw(handle)
    }

    override fun onStart() {
        super.onStart()
        lifecycle(NativeBridge.STARTED)
    }

    override fun onResume() {
        super.onResume()
        // Accessibility timeouts and contrast may have changed while another app was in front.
        if (themeStarted) themeFeed.push()
        followAppearance()
        lifecycle(NativeBridge.RESUMED)
    }

    /** Focus comes back after a dialog, the shade or a SystemUI restart, any of which can reset the bars. */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) followAppearance()
    }

    override fun onPause() {
        lifecycle(NativeBridge.PAUSED)
        super.onPause()
    }

    override fun onStop() {
        lifecycle(NativeBridge.STOPPED)
        super.onStop()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        @Suppress("DEPRECATION")
        if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) lifecycle(NativeBridge.TRIM_MEMORY)
    }

    override fun onDestroy() {
        if (themeStarted) {
            themeFeed.stop()
            themeStarted = false
        }
        if (handle != 0L) {
            if (isFinishing) lifecycle(NativeBridge.FINISHING)
            frameDriver.release()
            NativeBridge.nativeRelease(handle)
            handle = 0L
        }
        super.onDestroy()
    }

    private fun lifecycle(phase: Int) {
        if (handle != 0L) NativeBridge.nativeLifecycle(handle, phase)
    }

    /**
     * Status and navigation bar icons follow the appearance GPUI draws in: dark icons over a
     * light surface, light icons over a dark one. Read from the activity's own configuration,
     * which is current inside onConfigurationChanged. Theme.Pelage declares the same per
     * mode (`windowLightStatusBar`), so a platform reset to the theme's value agrees with this;
     * it is also asserted again on resume, focus and every insets dispatch.
     */
    private fun followAppearance() {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        val light = !isNight()
        if (controller.isAppearanceLightStatusBars != light || controller.isAppearanceLightNavigationBars != light) {
            DebugLog.d(TAG) { "system bars: light icons ${!light}" }
            controller.isAppearanceLightStatusBars = light
            controller.isAppearanceLightNavigationBars = light
        }
    }

    private fun isNight(): Boolean = ThemeFeed.isNight(resources.configuration)

    private fun pushConfig() {
        if (handle == 0L) return
        val metrics = resources.displayMetrics
        val viewConfig = ViewConfiguration.get(this)
        val bounds = windowManager.currentWindowMetrics.bounds
        val bars = insets.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
        )
        val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
        val display = display
        val mode = display?.mode
        config.apply {
            density = metrics.density
            fontScale = resources.configuration.fontScale
            widthPx = bounds.width()
            heightPx = bounds.height()
            safeArea[0] = bars.top.toFloat()
            safeArea[1] = bars.right.toFloat()
            safeArea[2] = bars.bottom.toFloat()
            safeArea[3] = bars.left.toFloat()
            // Beside the sidebar's list the page does not reach the start edge or its insets.
            if (::frame.isInitialized && frame.pageStart > 0) {
                val rtl = resources.configuration.layoutDirection == View.LAYOUT_DIRECTION_RTL
                safeArea[if (rtl) 1 else 3] = 0f
            }
            this.ime[0] = ime.top.toFloat()
            this.ime[1] = ime.right.toFloat()
            this.ime[2] = ime.bottom.toFloat()
            this.ime[3] = ime.left.toFloat()
            night = isNight()
            refreshHz = display?.refreshRate ?: 60f
            maxRefreshHz = display?.supportedModes
                ?.filter { mode == null || (it.physicalWidth == mode.physicalWidth && it.physicalHeight == mode.physicalHeight) }
                ?.maxOfOrNull { it.refreshRate } ?: refreshHz
            touchSlopPx = viewConfig.scaledTouchSlop.toFloat()
            doubleTapMs = ViewConfiguration.getDoubleTapTimeout()
            longPressMs = ViewConfiguration.getLongPressTimeout()
            minFlingPxPerS = viewConfig.scaledMinimumFlingVelocity.toFloat()
            scrollFriction = ViewConfiguration.getScrollFriction()
            xdpi = metrics.xdpi
            sdkInt = Build.VERSION.SDK_INT
        }
        NativeBridge.nativeConfig(handle, config.write())
    }

    private fun loadLibrary(): Boolean {
        val name = libraryName()
        if (name == null || !LIBRARY_NAME.matches(name)) {
            Log.e(TAG, "set the activity's $LIB_NAME_META meta-data to the app's library name")
            return false
        }
        return try {
            System.loadLibrary(name)
            true
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "could not load lib$name.so", error)
            false
        }
    }

    private fun libraryName(): String? {
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            packageManager.getActivityInfo(
                componentName,
                PackageManager.ComponentInfoFlags.of(PackageManager.GET_META_DATA.toLong()),
            )
        } else {
            @Suppress("DEPRECATION")
            packageManager.getActivityInfo(componentName, PackageManager.GET_META_DATA)
        }
        return info.metaData?.getString(LIB_NAME_META)
    }

    /**
     * Debuggable builds only: string extras named `NG_*` on the launch intent become environment
     * variables before the library loads (`adb shell am start ... --es NG_GALLERY_PAGE Dialogs`).
     * Release builds ignore them, so no other app can steer this one through its launcher.
     */
    private fun applyDebugEnvironment() {
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
        val extras = intent?.extras ?: return
        for (key in extras.keySet()) {
            if (!ENV_NAME.matches(key)) continue
            val value = extras.getString(key) ?: continue
            Os.setenv(key, value, true)
        }
    }

    /** A chord GPUI left unhandled runs the app's menu command it names, if one is enabled. */
    override fun onKeyShortcut(keyCode: Int, event: KeyEvent): Boolean {
        if (::controlHost.isInitialized) {
            val node = controlHost.keyCommands
            @Suppress("UNCHECKED_CAST")
            val entries = node?.props?.get(Prop.MENU) as? List<BatchMenuEntry>
            val index = entries?.let { KeyShortcuts.find(it, event) }
            if (node != null && index != null) {
                controlHost.sendMenuPick(node, index)
                return true
            }
        }
        return super.onKeyShortcut(keyCode, event)
    }

    /** The app's menu commands in the system's Keyboard Shortcuts helper (Meta+/). */
    override fun onProvideKeyboardShortcuts(
        data: MutableList<KeyboardShortcutGroup>,
        menu: Menu?,
        deviceId: Int,
    ) {
        super.onProvideKeyboardShortcuts(data, menu, deviceId)
        if (!::controlHost.isInitialized) return
        @Suppress("UNCHECKED_CAST")
        val entries = controlHost.keyCommands?.props?.get(Prop.MENU) as? List<BatchMenuEntry> ?: return
        data.addAll(KeyShortcuts.groups(entries))
    }

    /** GPUI's soft keyboard requests and text input focus ([GpuiSurfaceView.textInput]). */
    @Keep
    fun textInput(op: Int) {
        if (handle != 0L) surfaceView.textInput(op)
    }

    @Keep
    fun requestFrame() {
        if (handle != 0L) frameDriver.request()
    }

    @Keep
    fun setHighFrameRate(high: Boolean) {
        if (handle != 0L) surfaceView.setHighFrameRate(high, config.maxRefreshHz)
    }

    @Keep
    fun setBackEnabled(enabled: Boolean) {
        backCallback.isEnabled = enabled
    }

    @Keep
    fun readClipboard(): String? {
        val clipboard = getSystemService(ClipboardManager::class.java) ?: return null
        val clip = clipboard.primaryClip ?: return null
        if (clip.itemCount == 0) return null
        return PasteText.of(clip.getItemAt(0).text)
    }

    @Keep
    fun writeClipboard(text: String, sensitive: Boolean) {
        val clipboard = getSystemService(ClipboardManager::class.java) ?: return
        val clip = ClipData.newPlainText("", text)
        if (sensitive) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(EXTRA_IS_SENSITIVE, true)
            }
        }
        clipboard.setPrimaryClip(clip)
    }

    @Keep
    fun openUrl(url: String, scheme: String): Boolean = Links.open(this, url, scheme)

    @Keep
    fun measureControl(kind: Int, props: ByteBuffer?): Long = Metrics.measure(this, kind, props)

    /** `HapticFeedbackConstants` [constant] on the decor view; whether it played. */
    @Keep
    fun performHaptic(constant: Int): Boolean = window.decorView.performHapticFeedback(constant)

    /** Speaks [text] when an accessibility service is on, without moving its focus. */
    @Keep
    fun announce(text: String) {
        val a11y = getSystemService(AccessibilityManager::class.java) ?: return
        if (!a11y.isEnabled) return
        @Suppress("DEPRECATION")
        window.decorView.announceForAccessibility(text)
    }

    @Keep
    fun finishTask() {
        finishAndRemoveTask()
    }

    private companion object {
        const val TAG = "pelage"
        const val SLOW_INSETS_MS = 100L
        const val LIB_NAME_META = "dev.sluke.pelage.lib_name"
        // ClipDescription.EXTRA_IS_SENSITIVE (API 33); earlier releases ignore the key.
        const val EXTRA_IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
        val LIBRARY_NAME = Regex("[A-Za-z0-9_]{1,64}")
        val ENV_NAME = Regex("NG_[A-Z0-9_]{1,64}")
        const val REDRAW_EXTRA = "NG_SMOKE_REDRAW"
    }
}
