package dev.sluke.pelage.feedback

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class SwipeModelTest {
    @Test
    fun actionsReadFourFieldsLeadingFirst() {
        val actions = SwipeModel.actions(
            listOf("leading", "Complete", "check", "", "trailing", "Delete", "", "destructive", "x"),
        )
        assertEquals(
            listOf(
                SwipeRowAction(true, "Complete", "check", ""),
                SwipeRowAction(false, "Delete", "", "destructive"),
            ),
            actions,
        )
    }
}
