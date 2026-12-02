package dev.sluke.nativegpui.controls

import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import dev.sluke.nativegpui.bridge.BatchMenuEntry
import dev.sluke.nativegpui.bridge.EventKind
import dev.sluke.nativegpui.bridge.Kind
import dev.sluke.nativegpui.bridge.Prop
import dev.sluke.nativegpui.bridge.ScrollAxis
import dev.sluke.nativegpui.host.ControlHost
import dev.sluke.nativegpui.host.Metrics
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** One event as Rust reads it: kind, node, instance, channel and the payload's bytes. */
private class Sent(val kind: Int, val node: Long, val instance: Int, val channel: Int, val payload: ByteBuffer)

class ControlsTest {
    private val sent = mutableListOf<Sent>()
    private val host = ControlHost { buffer, length ->
        val bytes = ByteBuffer.allocate(length).order(ByteOrder.LITTLE_ENDIAN)
        val copy = buffer.duplicate().order(ByteOrder.LITTLE_ENDIAN)
        copy.position(0)
        copy.limit(length)
        bytes.put(copy)
        bytes.flip()
        bytes.position(16)
        val kind = bytes.get().toInt()
        val node = bytes.long
        val instance = bytes.int
        val channel = bytes.short.toInt()
        sent += Sent(kind, node, instance, channel, bytes.slice().order(ByteOrder.LITTLE_ENDIAN))
    }

    /** A control of `kind` at (x, y) in a clip at (clipX, clipY). */
    private fun place(id: Long, kind: Int, clipX: Float, clipY: Float, width: Float, height: Float) {
        host.node(id + 1000, 1, Kind.CLIP, 0, 0)
        host.frame(id + 1000, clipX, clipY, width, height)
        host.node(id, 7, kind, 0, id + 1000)
        host.frame(id, 0f, 0f, width, height)
    }

    private fun node(id: Long) = host.roots.flatMap { it.children }.first { it.id == id }

    @Test
    fun aCheckboxTurnsOnFromOffAndFromMixed() {
        assertEquals(Checked.ON, Checked.next(Checked.OFF))
        assertEquals(Checked.ON, Checked.next(Checked.MIXED))
        assertEquals(Checked.OFF, Checked.next(Checked.ON))
    }

    @Test
    fun valueEventsCarryTheirPayloadsOnTheirChannels() {
        place(5, Kind.CHECKBOX, 0f, 0f, 120f, 48f)
        val checkbox = node(5)
        host.sendInt(checkbox, 2)
        host.sendNumber(checkbox, 0.25)
        host.sendSubmit(checkbox, "go", FieldChannel.SUBMIT)
        host.sendMenuPick(checkbox, 3)
        host.sendColor(checkbox, 0xff00ff00.toInt())
        host.sendTextEdit(checkbox, 9, 1, 2, "hi")
        assertEquals(
            listOf(EventKind.INT, EventKind.NUMBER, EventKind.SUBMIT, EventKind.MENU_PICK, EventKind.COLOR, EventKind.TEXT_EDIT),
            sent.map { it.kind },
        )
        assertTrue(sent.all { it.node == 5L && it.instance == 7 })
        assertEquals(2L, sent[0].payload.long)
        assertEquals(0.25, sent[1].payload.double)
        assertEquals(FieldChannel.SUBMIT, sent[2].channel)
        assertEquals(3, sent[3].payload.int)
        assertEquals(0xff00ff00.toInt(), sent[4].payload.int)
        val edit = sent[5].payload
        assertEquals(9L, edit.long)
        assertEquals(1, edit.int)
        assertEquals(2, edit.int)
    }

    @Test
    fun aSliderKeepsItsOwnAxisInsideAScrollArea() {
        place(1, Kind.SLIDER, 16f, 100f, 300f, 48f)
        place(2, Kind.BUTTON, 16f, 200f, 100f, 48f)
        assertEquals(ScrollAxis.HORIZONTAL, host.ownDragAxesAt(50f, 120f))
        assertEquals(0, host.ownDragAxesAt(50f, 220f))
        assertEquals(0, host.ownDragAxesAt(5f, 120f))
        host.propBool(1, Prop.VERTICAL, true)
        assertEquals(ScrollAxis.VERTICAL, host.ownDragAxesAt(50f, 120f))
        host.hidden(1, true)
        assertEquals(0, host.ownDragAxesAt(50f, 120f))
    }

    @Test
    fun focusMovesOnOnlyToARegisteredField() {
        place(1, Kind.TEXT_FIELD, 0f, 0f, 280f, 56f)
        place(2, Kind.TEXT_FIELD, 0f, 60f, 280f, 56f)
        host.focusNext(1, 2)
        assertFalse(host.hasNext(1))
        val requester = FocusRequester()
        host.registerFocus(2, requester)
        assertTrue(host.hasNext(1))
        host.focusNext(1, 0)
        assertFalse(host.hasNext(1))
        host.focusNext(1, 2)
        host.unregisterFocus(2, requester)
        assertFalse(host.hasNext(1))
        host.registerFocus(2, requester)
        host.remove(1001)
        assertFalse(host.hasNext(1))
    }

    @Test
    fun rustTextAppliesOnlyOnceItHasSeenEveryEdit() {
        assertTrue(Fields.applies(rustGeneration = 4, reported = 4))
        assertTrue(Fields.applies(rustGeneration = 0, reported = 0))
        assertFalse(Fields.applies(rustGeneration = 3, reported = 4))
    }

    @Test
    fun hardwareKeysMapToTheCommandsAppsHandle() {
        assertEquals("moveUp:", Fields.command(Key.DirectionUp, shift = false, atStart = false, atEnd = false))
        assertEquals("insertBacktab:", Fields.command(Key.Tab, shift = true, atStart = false, atEnd = false))
        assertNull(Fields.command(Key.DirectionRight, shift = false, atStart = false, atEnd = false))
        assertEquals("moveRight:", Fields.command(Key.DirectionRight, shift = false, atStart = false, atEnd = true))
        assertNull(Fields.command(Key.A, shift = false, atStart = true, atEnd = true))
    }

    @Test
    fun sliderStopsAreTheTicksBetweenTheEnds() {
        assertEquals(3, Stops.steps(5, snap = true))
        assertEquals(0, Stops.steps(5, snap = false))
        assertEquals(0, Stops.steps(1, snap = true))
        assertEquals(2, Stops.index(2f, 0f, 4f, 3))
        assertEquals(-1, Stops.index(2f, 0f, 4f, 0))
    }

    @Test
    fun aStepperClampsOrWrapsAtItsEnds() {
        assertEquals(5.0, Stepping.next(4.0, 1.0, 0.0, 5.0, wraps = false, up = true))
        assertEquals(5.0, Stepping.next(5.0, 1.0, 0.0, 5.0, wraps = false, up = true))
        assertEquals(0.0, Stepping.next(5.0, 1.0, 0.0, 5.0, wraps = true, up = true))
        assertEquals(5.0, Stepping.next(0.0, 1.0, 0.0, 5.0, wraps = true, up = false))
        assertEquals(2.0, Stepping.next(1.0, 0.0, 0.0, 5.0, wraps = false, up = true))
    }

    @Test
    fun anInvertedOrNanRangeNeverThrows() {
        assertEquals(-3.0 to 5.0, Ranges.ordered(5.0..-3.0, 0.0, 1.0))
        assertEquals(0.0 to 4.0, Ranges.ordered(Double.NaN..4.0, 0.0, 1.0))
        assertEquals(0.0 to 5.0, Ranges.ordered(null, 0.0, 5.0))
        assertEquals(5.0, Ranges.clamp(9.0, 0.0, 5.0))
        assertEquals(5.0, Ranges.clamp(1.0, 5.0, -3.0))
        assertEquals(0.0, Ranges.clamp(Double.NaN, 0.0, 5.0))
    }

    @Test
    fun ratingsFillByHalfStarsAndMetersColourByThreshold() {
        assertEquals(5, Levels.stars(0.0, 5.0))
        assertEquals(listOf("star-fill", "star-fill", "star-fill", "star_half", "star"), (0 until 5).map { Levels.star(3.5, 0.0, it) })
        assertEquals(0, Levels.tone(2.0, 3.5, 4.5))
        assertEquals(1, Levels.tone(4.0, 3.5, 4.5))
        assertEquals(2, Levels.tone(4.5, 3.5, 4.5))
        assertEquals(0.4f, Levels.discrete(2.7, 0.0, 5.0))
    }

    @Test
    fun menuRowsCountDepthFirstAsRustReports() {
        fun item(title: String, vararg sub: BatchMenuEntry) =
            BatchMenuEntry.Item(title, "", true, false, 0, false, 0, "", "", 0, sub.toList())
        val rows = MenuRows.of(
            listOf(item("Rename"), BatchMenuEntry.Separator, item("Move", item("Inbox"), item("Archive")), item("Delete")),
        )
        assertEquals(listOf(0, 1, 2, 5), rows.map { it.index })
        assertEquals(listOf(3, 4), rows[2].children.map { it.index })
        assertEquals("Archive", MenuRows.find(rows, 4)?.title)
        assertNull(MenuRows.find(rows, 1))
        assertEquals("Ctrl+Shift+N", MenuRows.shortcut(item("New").copy(keyEquivalent = "n", keyModifiers = 8 or 4)))
    }

    @Test
    fun hsvRoundTripsArgb() {
        for (argb in listOf(0xffff0000.toInt(), 0xff00ff00.toInt(), 0x800000ff.toInt(), 0xff6750a4.toInt(), 0xff000000.toInt())) {
            val hsv = Hsv.fromArgb(argb)
            assertEquals(argb, Hsv.toArgb(hsv[0], hsv[1], hsv[2], hsv[3]))
        }
    }

    @Test
    fun datesRoundTripThroughThePickersUtcMidnights() {
        val zone = ZoneId.of("Pacific/Auckland")
        val date = LocalDate.of(2026, 12, 31)
        assertEquals(date, Dates.fromPickerMillis(Dates.pickerMillis(date)))
        val seconds = Dates.seconds(date, LocalTime.of(23, 30), zone)
        assertEquals(date.atTime(23, 30), Dates.local(seconds, zone))
    }

    @Test
    fun datesOutsideMaterialsDefaultYearsStaySelectable() {
        assertEquals(1899..2100, Dates.pickerYears(1899))
        assertEquals(1900..2304, Dates.pickerYears(2304))
        assertEquals(1900..2100, Dates.pickerYears(2026))
    }

    @Test
    fun anExtremeDateIsClampedInsteadOfOverflowing() {
        val zone = ZoneId.of("Pacific/Kiritimati")
        for (seconds in listOf(-1e20, 1e20, Double.NEGATIVE_INFINITY, Double.POSITIVE_INFINITY, Double.NaN)) {
            val shown = Dates.local(seconds, zone)
            assertTrue(shown.year in 1..9999, "$seconds shows ${shown.year}")
            Dates.pickerMillis(shown.toLocalDate())
        }
    }

    @Test
    fun measureFieldsSplitAsRustJoinsThem() {
        val props = ByteBuffer.wrap("2\u001fSave\u001f\u001f2".toByteArray())
        assertEquals(listOf("2", "Save", "", "2"), Metrics.fields(props))
        assertEquals(emptyList<String>(), Metrics.fields(null))
    }

    @Test
    fun colorRolesCarryTheirAlpha() {
        val scheme = lightColorScheme()
        assertEquals(scheme.onSurfaceVariant.copy(alpha = 0.7f), scheme.role(1 or (70 shl 8)))
        assertEquals(scheme.outlineVariant, scheme.role(12 or (100 shl 8)))
    }
}
