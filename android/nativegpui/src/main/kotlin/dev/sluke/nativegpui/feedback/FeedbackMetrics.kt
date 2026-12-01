package dev.sluke.nativegpui.feedback

import android.content.Context
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.sp
import dev.sluke.nativegpui.host.Metrics
import java.lang.ref.WeakReference
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.max

/** Sizes for the snackbar, measured with the text styles it draws with. Main thread only. */
internal object FeedbackMetrics {
    private var context = WeakReference<Context>(null)

    fun attach(context: Context) {
        this.context = WeakReference(context)
    }

    /** Material's snackbar: 48 dp for one line, 68 dp for two, 14 dp above and below the text. */
    private const val ONE_LINE = 48f
    private const val TWO_LINES = 68f
    private const val TEXT_PADDING = 14f
    private const val START = 16f
    private const val END = 8f
    private const val BUTTON_PADDING = 24f
    private const val ICON_BUTTON = 48f
    private val body = TextStyle(fontSize = 14.sp, lineHeight = 20.sp)
    private val label = TextStyle(fontSize = 14.sp, lineHeight = 20.sp)

    /** `props`: f32 width, u8 closable, then the title and action as u32-length UTF-8. */
    fun snackbar(props: ByteBuffer?): Long {
        val context = context.get() ?: return -1L
        val bytes = props?.duplicate()?.order(ByteOrder.LITTLE_ENDIAN) ?: return -1L
        val width = bytes.float
        val closable = bytes.get() != 0.toByte()
        val title = string(bytes) ?: return -1L
        val action = string(bytes) ?: return -1L
        val density = Density(context)
        val measurer = TextMeasurer(createFontFamilyResolver(context), density, LayoutDirection.Ltr)
        val dp = density.density
        var room = width - START - END
        if (action.isNotEmpty()) {
            room -= measurer.measure(action, label).size.width / dp + BUTTON_PADDING
        }
        if (closable) room -= ICON_BUTTON
        val text = measurer.measure(
            title,
            body,
            constraints = Constraints(maxWidth = (max(room, 1f) * dp).toInt()),
        )
        val lines = text.lineCount
        val height = when {
            lines <= 1 -> ONE_LINE
            lines == 2 -> TWO_LINES
            else -> ceil(text.size.height / dp) + TEXT_PADDING * 2
        }
        return Metrics.pack(width, height)
    }

    private fun string(bytes: ByteBuffer): String? {
        if (bytes.remaining() < 4) return null
        val length = bytes.int
        if (length < 0 || length > bytes.remaining()) return null
        val raw = ByteArray(length)
        bytes.get(raw)
        return String(raw, Charsets.UTF_8)
    }
}
