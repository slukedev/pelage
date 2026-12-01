package dev.sluke.nativegpui.feedback

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/** The Material Symbols alerts, snackbars and forms draw, without the icon library. */
internal object FeedbackIcons {
    val Warning: ImageVector by lazy {
        symbol("Warning", "M1,21 L23,21 L12,2 Z M13,18 L11,18 L11,16 L13,16 Z M13,14 L11,14 L11,10 L13,10 Z")
    }

    val ChevronRight: ImageVector by lazy {
        symbol("ChevronRight", "M10,6 L8.59,7.41 L13.17,12 L8.59,16.59 L10,18 L16,12 Z")
    }

    val ExpandMore: ImageVector by lazy {
        symbol("ExpandMore", "M16.59,8.59 L12,13.17 L7.41,8.59 L6,10 L12,16 L18,10 Z")
    }

    val Close: ImageVector by lazy {
        symbol(
            "Close",
            "M19,6.41 L17.59,5 L12,10.59 L6.41,5 L5,6.41 L10.59,12 L5,17.59 L6.41,19 L12,13.41 " +
                "L17.59,19 L19,17.59 L13.41,12 Z",
        )
    }

    private fun symbol(name: String, path: String): ImageVector =
        ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
            .addPath(PathParser().parsePathString(path).toNodes(), fill = SolidColor(Color.Black))
            .build()
}
