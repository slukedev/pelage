package dev.sluke.pelage.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.toArgb
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** What [ThemeWriter] records besides the colour scheme. */
data class SystemLook(
    val dark: Boolean,
    val highContrast: Boolean,
    val noAnimations: Boolean,
    val dynamic: Boolean,
    val contrast: Float,
    val durationScale: Float,
    val fontScale: Float,
    val bodySizeDp: Float,
    val interactiveTimeoutMs: Int,
    val contentTimeoutMs: Int,
    /** [ThemeFeed.textKey]: changes whenever text measures differently. */
    val textKey: Int = 0,
    val clock24Hour: Boolean = false,
    /** Sunday as 1 to Saturday as 7, as `java.util.Calendar` counts them; 0 when unknown. */
    val firstWeekday: Int = 0,
)

/**
 * The theme record for `NativeBridge.nativeTheme`, in the layout the Rust side's
 * `SystemTheme::decode` reads (`src/platform/android/system/theme.rs`). The scheme's roles are
 * written one per line in `MaterialRole` order; a Rust test checks this file keeps that order.
 */
class ThemeWriter {
    val buffer: ByteBuffer =
        ByteBuffer.allocateDirect((HEADER_WORDS + ROLES) * 4).order(ByteOrder.LITTLE_ENDIAN)

    fun write(scheme: ColorScheme, look: SystemLook): ByteBuffer {
        buffer.clear()
        buffer.putInt(MAGIC)
        buffer.putInt(VERSION)
        var flags = 0
        if (look.dark) flags = flags or DARK
        if (look.highContrast) flags = flags or HIGH_CONTRAST
        if (look.noAnimations) flags = flags or NO_ANIMATIONS
        if (look.dynamic) flags = flags or DYNAMIC
        if (look.clock24Hour) flags = flags or CLOCK_24_HOUR
        flags = flags or ((look.firstWeekday and 7) shl FIRST_WEEKDAY_SHIFT)
        buffer.putInt(flags)
        buffer.putFloat(look.contrast)
        buffer.putFloat(look.durationScale)
        buffer.putFloat(look.fontScale)
        buffer.putFloat(look.bodySizeDp)
        buffer.putInt(look.interactiveTimeoutMs)
        buffer.putInt(look.contentTimeoutMs)
        buffer.putInt(look.textKey)
        val colors = roles(scheme)
        buffer.putInt(colors.size)
        for (color in colors) buffer.putInt(color.toArgb())
        buffer.flip()
        return buffer
    }

    private fun roles(scheme: ColorScheme) = listOf(
        scheme.primary,
        scheme.onPrimary,
        scheme.primaryContainer,
        scheme.onPrimaryContainer,
        scheme.inversePrimary,
        scheme.secondary,
        scheme.onSecondary,
        scheme.secondaryContainer,
        scheme.onSecondaryContainer,
        scheme.tertiary,
        scheme.onTertiary,
        scheme.tertiaryContainer,
        scheme.onTertiaryContainer,
        scheme.background,
        scheme.onBackground,
        scheme.surface,
        scheme.onSurface,
        scheme.surfaceVariant,
        scheme.onSurfaceVariant,
        scheme.surfaceTint,
        scheme.inverseSurface,
        scheme.inverseOnSurface,
        scheme.error,
        scheme.onError,
        scheme.errorContainer,
        scheme.onErrorContainer,
        scheme.outline,
        scheme.outlineVariant,
        scheme.scrim,
        scheme.surfaceBright,
        scheme.surfaceDim,
        scheme.surfaceContainer,
        scheme.surfaceContainerHigh,
        scheme.surfaceContainerHighest,
        scheme.surfaceContainerLow,
        scheme.surfaceContainerLowest,
        scheme.primaryFixed,
        scheme.primaryFixedDim,
        scheme.onPrimaryFixed,
        scheme.onPrimaryFixedVariant,
        scheme.secondaryFixed,
        scheme.secondaryFixedDim,
        scheme.onSecondaryFixed,
        scheme.onSecondaryFixedVariant,
        scheme.tertiaryFixed,
        scheme.tertiaryFixedDim,
        scheme.onTertiaryFixed,
        scheme.onTertiaryFixedVariant,
    )

    companion object {
        const val MAGIC = 0x3154474e // "NGT1", little endian
        const val VERSION = 3
        const val HEADER_WORDS = 11
        const val ROLES = 48
        const val DARK = 1
        const val HIGH_CONTRAST = 2
        const val NO_ANIMATIONS = 4
        const val DYNAMIC = 8
        const val CLOCK_24_HOUR = 16
        const val FIRST_WEEKDAY_SHIFT = 8
    }
}
