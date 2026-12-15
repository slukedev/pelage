package dev.sluke.pelage.theme

import android.animation.ValueAnimator
import android.app.Activity
import android.app.UiModeManager
import android.content.res.Configuration
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.format.DateFormat
import android.util.TypedValue
import android.view.accessibility.AccessibilityManager
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.text.util.LocalePreferences
import java.nio.ByteBuffer
import java.util.concurrent.Executor

/** The colour scheme every hosted control and GPUI's content draw with. Main thread only. */
internal object CurrentScheme {
    var scheme by mutableStateOf<ColorScheme?>(null)
}

/**
 * Follows the system's look: light or dark, the wallpaper's dynamic colours, contrast (API 34),
 * the animator duration scale ("Remove animations" sets it to 0), the font scale, the
 * accessibility timeouts, the 12 or 24 hour clock and the first day of the week. [push] sends a record through [send] whenever any of it changed; the
 * activity calls it on configuration changes (night mode, wallpaper colours and font scale all
 * arrive as one) and on resume, and the listeners here cover the rest.
 */
class ThemeFeed(
    private val activity: Activity,
    private val send: (ByteBuffer, Int) -> Unit,
) {
    private val writer = ThemeWriter()
    private val main = Handler(Looper.getMainLooper())
    private val mainExecutor = Executor { main.post(it) }
    private var last = ByteArray(0)

    private val animatorObserver = object : ContentObserver(main) {
        override fun onChange(selfChange: Boolean) = push()
    }
    private val clockObserver = object : ContentObserver(main) {
        override fun onChange(selfChange: Boolean) = push()
    }
    private val contrastListener = UiModeManager.ContrastChangeListener { push() }

    fun start() {
        activity.contentResolver.registerContentObserver(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
            false,
            animatorObserver,
        )
        activity.contentResolver.registerContentObserver(
            Settings.System.getUriFor(Settings.System.TIME_12_24),
            false,
            clockObserver,
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            activity.getSystemService(UiModeManager::class.java)
                ?.addContrastChangeListener(mainExecutor, contrastListener)
        }
        push()
    }

    fun stop() {
        activity.contentResolver.unregisterContentObserver(animatorObserver)
        activity.contentResolver.unregisterContentObserver(clockObserver)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            activity.getSystemService(UiModeManager::class.java)
                ?.removeContrastChangeListener(contrastListener)
        }
    }

    /** Reads everything again and sends it if anything differs from the last record. */
    fun push() {
        val dark = isNight(activity.resources.configuration)
        val scheme = if (dark) dynamicDarkColorScheme(activity) else dynamicLightColorScheme(activity)
        val record = writer.write(scheme, look(dark))
        val bytes = ByteArray(record.limit())
        record.get(bytes)
        record.rewind()
        if (bytes.contentEquals(last)) return
        last = bytes
        CurrentScheme.scheme = scheme
        send(record, record.limit())
    }

    private fun look(dark: Boolean): SystemLook {
        val contrast = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            activity.getSystemService(UiModeManager::class.java)?.contrast ?: 0f
        } else {
            0f
        }
        val scale = Settings.Global.getFloat(
            activity.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f,
        )
        val metrics = activity.resources.displayMetrics
        val body = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, BODY_SP, metrics) /
            metrics.density
        val a11y = activity.getSystemService(AccessibilityManager::class.java)
        return SystemLook(
            dark = dark,
            highContrast = contrast >= HIGH_CONTRAST,
            noAnimations = !ValueAnimator.areAnimatorsEnabled() || scale == 0f,
            dynamic = true,
            contrast = contrast,
            durationScale = scale,
            fontScale = activity.resources.configuration.fontScale,
            bodySizeDp = body,
            interactiveTimeoutMs = a11y?.getRecommendedTimeoutMillis(
                0,
                AccessibilityManager.FLAG_CONTENT_CONTROLS,
            ) ?: 0,
            contentTimeoutMs = a11y?.getRecommendedTimeoutMillis(
                0,
                AccessibilityManager.FLAG_CONTENT_TEXT,
            ) ?: 0,
            clock24Hour = DateFormat.is24HourFormat(activity),
            firstWeekday = firstWeekday(LocalePreferences.getFirstDayOfWeek()),
            textKey = activity.resources.configuration.let { config ->
                textKey(config.locales.toLanguageTags(), DateFormat.is24HourFormat(activity), config.fontWeightAdjustment)
            },
        )
    }

    companion object {
        /** Material's `bodyLarge`. */
        private const val BODY_SP = 16f

        /** UiModeManager's medium contrast and above. */
        private const val HIGH_CONTRAST = 0.5f

        /**
         * What changes measured text besides density and font scale, as one number: Rust keys its
         * measurement cache on it, so a language, clock or bold text change measures again.
         */
        fun textKey(languageTags: String, is24Hour: Boolean, fontWeightAdjustment: Int): Int =
            listOf(languageTags, is24Hour, fontWeightAdjustment).hashCode()

        /**
         * `LocalePreferences`' day ("sun" to "sat"), the user's regional preference or else the
         * locale's, as `java.util.Calendar` numbers it; 0 when unknown.
         */
        fun firstWeekday(day: String): Int =
            listOf("sun", "mon", "tue", "wed", "thu", "fri", "sat").indexOf(day) + 1

        fun isNight(configuration: Configuration): Boolean =
            configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
                Configuration.UI_MODE_NIGHT_YES
    }
}
