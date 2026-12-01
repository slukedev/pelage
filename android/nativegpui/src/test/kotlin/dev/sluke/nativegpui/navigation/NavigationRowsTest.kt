package dev.sluke.nativegpui.navigation

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class NavigationRowsTest {
    private fun row(id: String, depth: Int, flags: Int) = listOf(id, id.uppercase(), "", "", "$depth", "$flags")

    private val items =
        row("mail", 0, NavRow.GROUP or NavRow.PARENT or NavRow.EXPANDED) +
            row("inbox", 1, NavRow.PARENT) +
            row("receipts", 2, 0) +
            row("sent", 1, 0) +
            row("labels", 0, NavRow.GROUP or NavRow.PARENT) +
            row("work", 1, 0)

    @Test
    fun rowsParseInStridesOfSix() {
        val rows = parseRows(items)
        assertEquals(listOf("mail", "inbox", "receipts", "sent", "labels", "work"), rows.map { it.id })
        assertEquals("INBOX", rows[1].title)
        assertEquals(2, rows[2].depth)
    }

    @Test
    fun aTruncatedOrMalformedListKeepsTheRowsBeforeIt() {
        assertEquals(1, parseRows(row("a", 0, 0) + listOf("b", "B")).size)
        assertEquals(0, parseRows(listOf("a", "A", "", "", "deep", "0")).size)
    }

    @Test
    fun onAPhoneGroupsStayOpenButCollapsedRowsHideTheirChildren() {
        val visible = visibleRows(parseRows(items), wide = false).map { it.id }
        assertEquals(listOf("mail", "inbox", "sent", "labels", "work"), visible)
    }

    @Test
    fun besideThePageACollapsedGroupHidesItsRows() {
        val visible = visibleRows(parseRows(items), wide = true).map { it.id }
        assertEquals(listOf("mail", "inbox", "sent", "labels"), visible)
    }

    @Test
    fun sectionsSplitAtGroupHeadersAndIndentFromTheGroup() {
        val sections = sections(visibleRows(parseRows(items), wide = false))
        assertEquals(4, sections.size)
        val mail = sections[1] as NavSection.Items
        assertEquals(listOf("inbox", "sent"), mail.rows.map { it.id })
        assertEquals(1, mail.base)
    }
}
