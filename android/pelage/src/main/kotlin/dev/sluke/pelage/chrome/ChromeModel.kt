package dev.sluke.pelage.chrome

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** Event channels on the tab bar node, as `chrome.rs` numbers them. */
internal object TabChannel {
    const val PICK = 0
    const val INSET_LEFT = 1
    const val INSET_RIGHT = 2
    const val INSET_BOTTOM = 3
    const val BACK = 4
    const val BACK_PROGRESS = 5
    const val BACK_CANCEL = 6
}

/** Event channels on the page chrome node, as `chrome.rs` numbers them. */
internal object ChromeChannel {
    const val ACTION = 0
    const val TOOLBAR = 1
    const val PRIMARY = 2
    const val PRIMARY_ITEM = 3
    const val QUERY = 4
    const val SUBMIT = 5
    const val PICK = 6
}

/** Event channels on the sheet node, as `sheet.rs` numbers them. */
internal object SheetChannel {
    const val DISMISS = 0
    const val BACK = 1
    /** The back gesture or key committed: GPUI pops a pushed page, else closes the sheet. */
    const val BACK_DONE = 2
}

/** What the tab bar or rail tells the chrome around the page; snapshot state, main thread only. */
class ChromeUi {
    /** The navigation rail is showing, and holds the floating action button in its header. */
    var rail by mutableStateOf(false)
        internal set

    /** The navigation bar's height in dp, 0 without one. */
    var barHeight by mutableFloatStateOf(0f)
        internal set
}

internal data class TabRow(
    val id: String,
    val title: String,
    val symbol: String,
    /** A count or short word; empty for none. */
    val badge: String,
)

internal data class ChromeAction(
    val id: String,
    val title: String,
    val symbol: String,
    val enabled: Boolean,
    /** A menu's row, always under More options. */
    val overflow: Boolean = false,
)

internal data class SearchRow(
    val id: String,
    val title: String,
    val detail: String,
    val symbol: String,
    val group: String,
)

/** A heading and the results under it, in the order groups first appear. */
internal data class SearchGroup(val title: String, val rows: List<SearchRow>)

internal object ChromeModel {
    private const val TAB_STRIDE = 4
    private const val ACTION_STRIDE = 5
    private const val RESULT_STRIDE = 5

    /** How many actions fit as icon buttons beside the title: compact windows and wider ones. */
    const val COMPACT_ROOM = 2
    const val WIDE_ROOM = 4

    fun tabs(fields: List<String>): List<TabRow> = fields.chunked(TAB_STRIDE)
        .filter { it.size == TAB_STRIDE }
        .map { TabRow(it[0], it[1], it[2], it[3]) }

    fun actions(fields: List<String>): List<ChromeAction> = fields.chunked(ACTION_STRIDE)
        .filter { it.size == ACTION_STRIDE }
        .map { ChromeAction(it[0], it[1], it[2], it[3] == "1", it[4] == "1") }

    fun results(fields: List<String>): List<SearchGroup> = fields.chunked(RESULT_STRIDE)
        .filter { it.size == RESULT_STRIDE }
        .map { SearchRow(it[0], it[1], it[2], it[3], it[4]) }
        .groupBy { it.group }
        .map { (group, rows) -> SearchGroup(group, rows) }

    /** All buttons when they fit, else one fewer, the rest under More options. */
    fun shown(count: Int, room: Int): Int = if (count <= room) count else (room - 1).coerceAtLeast(0)
}
