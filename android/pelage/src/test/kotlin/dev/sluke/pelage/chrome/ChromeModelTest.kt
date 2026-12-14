package dev.sluke.pelage.chrome

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class ChromeModelTest {
    @Test
    fun tabsReadFourFieldsWithTheirBadges() {
        val rows = ChromeModel.tabs(listOf("today", "Today", "sunny", "3", "work", "Work", "", ""))
        assertEquals(listOf(TabRow("today", "Today", "sunny", "3"), TabRow("work", "Work", "", "")), rows)
    }

    @Test
    fun actionsReadFiveFieldsAndDropAPartialOne() {
        val actions = ChromeModel.actions(
            listOf("find", "Search", "search", "1", "0", "sort#0", "By Name", "", "0", "1", "x"),
        )
        assertEquals(
            listOf(ChromeAction("find", "Search", "search", true), ChromeAction("sort#0", "By Name", "", false, true)),
            actions,
        )
    }

    @Test
    fun resultsGroupInTheOrderGroupsFirstAppear() {
        val groups = ChromeModel.results(
            listOf(
                "a", "Essay", "", "", "Assignments",
                "t", "Call Dana", "", "", "Tasks",
                "b", "Lab", "Due Friday", "", "Assignments",
            ),
        )
        assertEquals(listOf("Assignments", "Tasks"), groups.map { it.title })
        assertEquals(listOf("a", "b"), groups[0].rows.map { it.id })
    }

    @Test
    fun actionsPastTheRoomGoUnderMoreOptions() {
        assertEquals(2, ChromeModel.shown(2, 2))
        assertEquals(1, ChromeModel.shown(3, 2))
        assertEquals(4, ChromeModel.shown(4, 4))
        assertEquals(3, ChromeModel.shown(6, 4))
    }
}
