package dev.sluke.nativegpui.navigation

import androidx.compose.runtime.Immutable

/** One sidebar row as `src/platform/android/sidebar.rs` flattens it, in preorder. */
@Immutable
internal data class NavRow(
    val id: String,
    val title: String,
    val symbol: String,
    val badge: String,
    val depth: Int,
    val flags: Int,
) {
    val isGroup: Boolean get() = flags and GROUP != 0
    val isMuted: Boolean get() = flags and MUTED != 0
    val hasChildren: Boolean get() = flags and PARENT != 0
    val isExpanded: Boolean get() = flags and EXPANDED != 0

    companion object {
        const val STRIDE = 6
        const val GROUP = 1
        const val MUTED = 2
        const val PARENT = 4
        const val EXPANDED = 8
    }
}

/** The `Items` prop as rows; a malformed list (never sent by Rust) yields the rows before it. */
internal fun parseRows(items: List<String>): List<NavRow> {
    val rows = ArrayList<NavRow>(items.size / NavRow.STRIDE)
    var at = 0
    while (at + NavRow.STRIDE <= items.size) {
        val depth = items[at + 4].toIntOrNull() ?: break
        val flags = items[at + 5].toIntOrNull() ?: break
        rows += NavRow(items[at], items[at + 1], items[at + 2], items[at + 3], depth, flags)
        at += NavRow.STRIDE
    }
    return rows
}

/**
 * The rows a person sees: children of a collapsed row are hidden. On a phone-sized window groups
 * are subheaders and always open; beside a page they collapse like any parent.
 */
internal fun visibleRows(rows: List<NavRow>, wide: Boolean): List<NavRow> {
    val out = ArrayList<NavRow>(rows.size)
    var hiddenBelow = Int.MAX_VALUE
    for (row in rows) {
        if (row.depth > hiddenBelow) continue
        hiddenBelow = Int.MAX_VALUE
        out += row
        val collapses = row.hasChildren && !row.isExpanded && (wide || !row.isGroup)
        if (collapses) hiddenBelow = row.depth
    }
    return out
}

/** Runs of item rows between group headers, each drawn as one segmented list. */
internal sealed interface NavSection {
    data class Header(val row: NavRow) : NavSection

    /** [base] is the depth of the run's least indented rows. */
    data class Items(val rows: List<NavRow>, val base: Int) : NavSection
}

internal fun sections(rows: List<NavRow>): List<NavSection> {
    val out = mutableListOf<NavSection>()
    var run = mutableListOf<NavRow>()
    var base = 0
    for (row in rows) {
        if (row.isGroup) {
            if (run.isNotEmpty()) out += NavSection.Items(run, base)
            run = mutableListOf()
            base = row.depth + 1
            out += NavSection.Header(row)
        } else {
            run += row
        }
    }
    if (run.isNotEmpty()) out += NavSection.Items(run, base)
    return out
}
