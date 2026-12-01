@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.nativegpui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext

/**
 * Material 3 Expressive around every hosted control: the wallpaper's dynamic colours (API 31+,
 * this library's floor), the expressive motion scheme's springs, and the theme's shape scale and
 * typography. The scheme is the one [ThemeFeed] sent GPUI, so drawn content and hosted controls
 * match. Controls read all of it from `MaterialTheme`, never from their own constants.
 */
@Composable
fun NativeGpuiTheme(content: @Composable () -> Unit) {
    val context = LocalContext.current
    val dark = isSystemInDarkTheme()
    val colors = CurrentScheme.scheme
        ?: if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    MaterialExpressiveTheme(
        colorScheme = colors,
        motionScheme = MotionScheme.expressive(),
        content = content,
    )
}
