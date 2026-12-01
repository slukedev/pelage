package dev.sluke.nativegpui

import android.content.Context
import android.widget.FrameLayout

/**
 * The activity's root: GPUI's surface at the bottom, the control layer above it. Touch
 * arbitration between hosted controls and GPUI lives here once controls are hosted.
 */
class NativeGpuiLayout(context: Context) : FrameLayout(context)
