package dev.sluke.nativegpui.bridge

import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.random.Random
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assertions.fail
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows

/** Records every sink call as a line, so a test compares a whole frame at once. */
private class Recorder : BatchSink {
    val calls = mutableListOf<String>()
    var menus = mutableListOf<List<BatchMenuEntry>>()

    override fun begin(windowId: Int, sequence: Long, flags: Int) {
        calls += "begin w=$windowId seq=$sequence flags=$flags"
    }

    override fun node(id: Long, instance: Int, kind: Int, layer: Int, parent: Long) {
        calls += "node $id inst=$instance kind=$kind layer=$layer parent=$parent"
    }

    override fun remove(id: Long) {
        calls += "remove $id"
    }

    override fun parent(id: Long, parent: Long) {
        calls += "parent $id -> $parent"
    }

    override fun frame(id: Long, x: Float, y: Float, width: Float, height: Float) {
        calls += "frame $id $x,$y ${width}x$height"
    }

    override fun hidden(id: Long, hidden: Boolean) {
        calls += "hidden $id $hidden"
    }

    override fun alpha(id: Long, alpha: Float) {
        calls += "alpha $id $alpha"
    }

    override fun propBool(id: Long, prop: Int, value: Boolean) {
        calls += "prop $id $prop bool $value"
    }

    override fun propInt(id: Long, prop: Int, value: Int) {
        calls += "prop $id $prop int $value"
    }

    override fun propLong(id: Long, prop: Int, value: Long) {
        calls += "prop $id $prop long $value"
    }

    override fun propFloat(id: Long, prop: Int, value: Float) {
        calls += "prop $id $prop float $value"
    }

    override fun propDouble(id: Long, prop: Int, value: Double) {
        calls += "prop $id $prop double $value"
    }

    override fun propString(id: Long, prop: Int, value: String) {
        calls += "prop $id $prop str $value"
    }

    override fun propStrings(id: Long, prop: Int, value: List<String>) {
        calls += "prop $id $prop strs $value"
    }

    override fun propArgb(id: Long, prop: Int, argb: Int) {
        calls += "prop $id $prop argb ${Integer.toHexString(argb)}"
    }

    override fun propMenu(id: Long, prop: Int, entries: List<BatchMenuEntry>) {
        calls += "prop $id $prop menu ${entries.size}"
        menus += entries
    }

    override fun propDoubleRange(id: Long, prop: Int, start: Double, end: Double) {
        calls += "prop $id $prop drange $start..$end"
    }

    override fun propIntRange(id: Long, prop: Int, start: Int, end: Int) {
        calls += "prop $id $prop irange $start..$end"
    }

    override fun propBools(id: Long, prop: Int, value: BooleanArray) {
        calls += "prop $id $prop bools ${value.contentToString()}"
    }

    override fun propNull(id: Long, prop: Int) {
        calls += "prop $id $prop null"
    }

    override fun z(id: Long, z: Float) {
        calls += "z $id $z"
    }

    override fun focusNext(from: Long, to: Long) {
        calls += "focus $from -> $to"
    }

    override fun scrollRegions(count: Int) {
        calls += "scroll $count"
    }

    override fun scrollRegion(x: Float, y: Float, width: Float, height: Float, axes: Int) {
        calls += "region $x,$y ${width}x$height axes=$axes"
    }

    override fun a11yBegin(count: Int) {
        calls += "a11y $count"
    }

    override fun a11yNode(
        id: Long,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        role: Int,
        states: Int,
        actions: Int,
        name: String,
        value: String,
    ) {
        calls += "a11y-node $id $x,$y ${width}x$height role=$role states=$states actions=$actions name=$name value=$value"
    }

    override fun a11yControl(id: Long) {
        calls += "a11y-control $id"
    }

    override fun present(mode: Int, token: Long) {
        calls += "present $mode $token"
    }

    override fun end() {
        calls += "end"
    }
}

private fun resource(name: String): ByteArray =
    BatchTest::class.java.getResourceAsStream("/batch-golden/$name")?.use { it.readBytes() }
        ?: fail("batch-golden/$name is missing; run the Rust tests with NG_WRITE_GOLDEN=1")

private fun direct(bytes: ByteArray): ByteBuffer =
    ByteBuffer.allocateDirect(bytes.size).order(ByteOrder.LITTLE_ENDIAN).apply {
        put(bytes)
        flip()
    }

private fun bytesOf(buffer: ByteBuffer): ByteArray {
    val out = ByteArray(buffer.remaining())
    buffer.duplicate().get(out)
    return out
}

private fun decode(bytes: ByteArray): Recorder = Recorder().also { BatchDecoder().apply(direct(bytes), it) }

private fun item(
    title: String,
    symbol: String = "",
    enabled: Boolean = true,
    alternate: Boolean = false,
    checked: Int = 0,
    dot: Int? = null,
    fileIcon: String = "",
    key: String = "",
    modifiers: Int = 0,
    submenu: List<BatchMenuEntry> = emptyList(),
) = BatchMenuEntry.Item(
    title = title,
    symbol = symbol,
    enabled = enabled,
    alternate = alternate,
    checked = checked,
    hasDot = dot != null,
    dotArgb = dot ?: 0,
    fileIcon = fileIcon,
    keyEquivalent = key,
    keyModifiers = modifiers,
    submenu = submenu,
)

/** Hand-built batches for the cases Rust's writer never produces. */
private fun raw(
    ops: Int,
    version: Int = Wire.VERSION,
    body: ByteBuffer.() -> Unit,
): ByteArray {
    val buffer = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
    buffer.putInt(Wire.BATCH_MAGIC).putShort(version.toShort()).putShort(0).putInt(1).putInt(ops).putLong(1)
    buffer.body()
    return buffer.array().copyOf(buffer.position())
}

private fun ByteBuffer.str(text: String) {
    val bytes = text.toByteArray(Charsets.UTF_8)
    putInt(bytes.size).put(bytes)
}

private fun goldenDir(): File = File(System.getProperty("ng.goldenDir") ?: "src/test/resources/batch-golden")

private val writingGoldens = System.getenv("NG_WRITE_GOLDEN") == "1"

private fun refusal(bytes: ByteArray): BatchFormatException {
    val recorder = Recorder()
    val error = assertThrows<BatchFormatException> { BatchDecoder().apply(direct(bytes), recorder) }
    assertEquals(emptyList<String>(), recorder.calls, "a refused batch must apply nothing")
    return error
}

class BatchTest {
    private val goldens =
        listOf("frame-basic.bin", "props-all-types.bin", "menu-nested.bin", "a11y-scroll.bin", "unicode.bin")

    @Test
    fun frameBasicGoldenAppliesEveryGeometryOp() {
        assertEquals(
            listOf(
                "begin w=7 seq=42 flags=${Flag.GEOMETRY or Flag.RESTACKED}",
                "node 1 inst=1 kind=${Kind.CLIP} layer=0 parent=0",
                "node 2 inst=3 kind=${Kind.BUTTON} layer=0 parent=1",
                "frame 1 10.0,20.0 300.0x44.0",
                "frame 2 0.0,0.0 120.5x40.0",
                "hidden 2 false",
                "alpha 2 0.5",
                "prop 2 ${Prop.TITLE} str Save",
                "prop 2 ${Prop.ENABLED} bool true",
                "z 1 0.0",
                "z 2 1.0",
                "focus 2 -> 0",
                "parent 2 -> 0",
                "node 3 inst=9 kind=${Kind.LABEL} layer=1 parent=0",
                "remove 3",
                "present ${PresentMode.MERGE_ON_DRAW} -5",
                "end",
            ),
            decode(resource("frame-basic.bin")).calls,
        )
    }

    @Test
    fun propsGoldenCarriesEveryValueType() {
        assertEquals(
            listOf(
                "begin w=1 seq=2 flags=0",
                "prop 10 ${Prop.ENABLED} bool false",
                "prop 10 ${Prop.SELECTED_INDEX} int -1",
                "prop 10 ${Prop.TEXT_GENERATION} long ${1L shl 40}",
                "prop 10 ${Prop.FONT_SIZE} float 17.5",
                "prop 10 ${Prop.VALUE} double 0.25",
                "prop 10 ${Prop.TEXT} str hello",
                "prop 10 ${Prop.ITEMS} strs [One, Two, ]",
                "prop 10 ${Prop.COLOR} argb 80ff0000",
                "prop 10 ${Prop.MENU} menu 1",
                "prop 10 ${Prop.WIDTH} null",
                "prop 10 ${Prop.RANGE} drange -1.0..1.0",
                "prop 10 ${Prop.SELECTION} irange 2..5",
                "prop 10 ${Prop.SEGMENTS_ENABLED} bools [true, false, true]",
                "end",
            ),
            decode(resource("props-all-types.bin")).calls,
        )
    }

    @Test
    fun menuGoldenDecodesTheNestedTree() {
        val expected =
            listOf(
                item("Rename", symbol = "pencil", key = "r", modifiers = KeyModifier.PLATFORM),
                BatchMenuEntry.Separator,
                item("Delete", symbol = "delete", enabled = false),
                item("Tag", alternate = true, checked = 1, dot = 0xff123456.toInt()),
                item(
                    "More",
                    submenu = listOf(item("Inner"), item("Nested", submenu = listOf(item("Deep", checked = 2)))),
                ),
                item("File", fileIcon = "ext:zip"),
            )
        assertEquals(listOf(expected), decode(resource("menu-nested.bin")).menus)
    }

    @Test
    fun a11yGoldenReplacesRegionsAndMirrorInReadingOrder() {
        assertEquals(
            listOf(
                "begin w=1 seq=4 flags=${Flag.A11Y}",
                "scroll 2",
                "region 0.0,100.0 400.0x600.0 axes=${ScrollAxis.VERTICAL}",
                "region 0.0,0.0 400.0x80.0 axes=${ScrollAxis.HORIZONTAL or ScrollAxis.VERTICAL}",
                "a11y 3",
                "a11y-node 900 16.0,120.0 200.0x24.0 role=${A11yRole.HEADING} states=0 actions=0 name=Account value=",
                "a11y-control 2",
                "a11y-node 901 16.0,160.0 368.0x48.0 role=${A11yRole.BUTTON} " +
                    "states=${A11yState.SELECTED or A11yState.FOCUSED} " +
                    "actions=${A11yAction.CLICK or A11yAction.LONG_CLICK} name=Sign out value=now",
                "end",
            ),
            decode(resource("a11y-scroll.bin")).calls,
        )
    }

    @Test
    fun unicodeGoldenDecodesStringsIntact() {
        assertEquals(
            listOf(
                "begin w=1 seq=5 flags=0",
                "prop 12 ${Prop.TEXT} str naïve café, 日本語, " +
                    "👩‍👩‍👧, é",
                "prop 12 ${Prop.PLACEHOLDER} str ",
                "prop 12 ${Prop.ITEMS} strs [𝄞, Ωmega]",
                "end",
            ),
            decode(resource("unicode.bin")).calls,
        )
    }

    @Test
    fun decoderReadsBetweenPositionAndLimitAndLeavesThemAlone() {
        val golden = resource("frame-basic.bin")
        val buffer = ByteBuffer.allocateDirect(golden.size + 16)
        buffer.position(7)
        buffer.put(golden)
        buffer.put(byteArrayOf(9, 9, 9))
        buffer.position(7).limit(7 + golden.size)
        val recorder = Recorder()
        BatchDecoder().apply(buffer, recorder)
        assertEquals(
            Triple(decode(golden).calls, 7, 7 + golden.size),
            Triple(recorder.calls, buffer.position(), buffer.limit()),
        )
    }

    @Test
    fun oneDecoderAppliesManyBatchesInARow() {
        val decoder = BatchDecoder()
        val recorder = Recorder()
        repeat(3) { goldens.forEach { decoder.apply(direct(resource(it)), recorder) } }
        assertEquals(3 * goldens.sumOf { decode(resource(it)).calls.size }, recorder.calls.size)
    }

    @Test
    fun aMalformedLastOpRefusesTheWholeBatch() {
        val bytes = resource("frame-basic.bin")
        bytes[bytes.size - 9] = 7 // PRESENT's mode byte
        refusal(bytes)
    }

    @Test
    fun wrongMagicIsRefused() {
        val bytes = resource("frame-basic.bin")
        bytes[0] = 'X'.code.toByte()
        assertEquals(0, refusal(bytes).offset)
    }

    @Test
    fun anotherProtocolVersionIsRefused() {
        assertEquals(4, refusal(raw(0, version = Wire.VERSION + 1) {}).offset)
    }

    @Test
    fun unknownHeaderFlagsAreRefused() {
        val bytes = resource("frame-basic.bin")
        bytes[7] = 0x80.toByte()
        assertEquals(6, refusal(bytes).offset)
    }

    @Test
    fun trailingBytesAreRefused() {
        refusal(resource("frame-basic.bin") + byteArrayOf(0))
    }

    @Test
    fun anOpCountPastTheEndIsRefused() {
        val bytes = resource("frame-basic.bin")
        bytes[12] = (bytes[12] + 1).toByte()
        refusal(bytes)
    }

    @Test
    fun unknownOpcodeIsRefused() {
        assertEquals(Wire.BATCH_HEADER_LEN, refusal(raw(1) { put(0x7f) }).offset)
    }

    @Test
    fun nodeIdZeroIsRefused() {
        refusal(raw(1) { put(Op.REMOVE.toByte()).putLong(0) })
    }

    @Test
    fun unknownKindIsRefused() {
        refusal(raw(1) { put(Op.NODE.toByte()).putLong(1).putInt(1).putShort(999).put(0).putLong(0) })
    }

    @Test
    fun nonFiniteFrameIsRefused() {
        refusal(raw(1) { put(Op.FRAME.toByte()).putLong(1).putFloat(Float.NaN).putFloat(0f).putFloat(1f).putFloat(1f) })
    }

    @Test
    fun negativeFrameSizeIsRefused() {
        refusal(raw(1) { put(Op.FRAME.toByte()).putLong(1).putFloat(0f).putFloat(0f).putFloat(-1f).putFloat(1f) })
    }

    @Test
    fun alphaOutsideZeroToOneIsRefused() {
        refusal(raw(1) { put(Op.ALPHA.toByte()).putLong(1).putFloat(1.5f) })
    }

    @Test
    fun boolOtherThanZeroOrOneIsRefused() {
        refusal(raw(1) { put(Op.HIDDEN.toByte()).putLong(1).put(2) })
    }

    @Test
    fun unknownPropIsRefused() {
        refusal(raw(1) { put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(9999).put(PropType.NULL.toByte()) })
    }

    @Test
    fun propSentWithTheWrongTypeIsRefused() {
        refusal(
            raw(1) {
                put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(Prop.ENABLED.toShort()).put(PropType.STR.toByte())
                str("yes")
            },
        )
    }

    @Test
    fun anyPropMayBeReset() {
        val bytes =
            raw(1) { put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(Prop.MENU.toShort()).put(PropType.NULL.toByte()) }
        assertEquals("prop 1 ${Prop.MENU} null", decode(bytes).calls[1])
    }

    @Test
    fun invalidUtf8IsRefused() {
        for (bad in listOf(byteArrayOf(0xff.toByte()), byteArrayOf(0xc0.toByte(), 0x80.toByte()), byteArrayOf(0xed.toByte(), 0xa0.toByte(), 0x80.toByte()))) {
            refusal(
                raw(1) {
                    put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(Prop.TEXT.toShort()).put(PropType.STR.toByte())
                    putInt(bad.size).put(bad)
                },
            )
        }
    }

    @Test
    fun stringLongerThanTheBatchIsRefused() {
        refusal(
            raw(1) {
                put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(Prop.TEXT.toShort()).put(PropType.STR.toByte())
                putInt(Int.MAX_VALUE)
            },
        )
    }

    private fun nestedMenu(depth: Int): ByteArray =
        raw(1) {
            put(Op.PROPS.toByte()).putLong(1).putInt(1).putShort(Prop.MENU.toShort()).put(PropType.MENU.toByte())
            repeat(depth) {
                putInt(1).put(MenuTag.ITEM.toByte()).put(MenuFlag.ENABLED.toByte()).put(0)
                str("level")
                str("")
                str("")
                str("")
                put(0)
            }
            putInt(0)
        }

    @Test
    fun menusAtTheDepthLimitDecode() {
        assertEquals(1, decode(nestedMenu(Wire.MAX_MENU_DEPTH)).menus.size)
    }

    @Test
    fun menusPastTheDepthLimitAreRefused() {
        refusal(nestedMenu(Wire.MAX_MENU_DEPTH + 1))
    }

    @Test
    fun everyTruncationOfEveryGoldenIsRefused() {
        for (name in goldens) {
            val bytes = resource(name)
            for (length in 0 until bytes.size) refusal(bytes.copyOf(length))
        }
    }

    @Test
    fun mangledBatchesOnlyEverThrowBatchFormatExceptionAndApplyNothing() {
        val random = Random(0x5eed)
        for (name in goldens) {
            val original = resource(name)
            repeat(4000) {
                val bytes =
                    if (random.nextBoolean()) {
                        original.copyOf(random.nextInt(original.size))
                    } else {
                        original.copyOf().also { mangled ->
                            repeat(1 + random.nextInt(4)) {
                                val at = random.nextInt(mangled.size)
                                mangled[at] = (mangled[at].toInt() xor (1 shl random.nextInt(8))).toByte()
                            }
                        }
                    }
                val recorder = Recorder()
                try {
                    BatchDecoder().apply(direct(bytes), recorder)
                } catch (refused: BatchFormatException) {
                    assertTrue(recorder.calls.isEmpty(), "$name: refused after applying ${recorder.calls}")
                } catch (other: Throwable) {
                    fail("$name: ${other::class.simpleName} instead of BatchFormatException", other)
                }
            }
        }
    }

    // Events, Kotlin to Rust. These goldens are Kotlin's to write; Rust's tests decode them.

    private fun allKinds(writer: EventWriter): ByteBuffer {
        writer.bool(5, 1, 0, true)
        writer.int(5, 1, 0, -7_000_000_000)
        writer.number(6, 2, 0, 0.75)
        writer.text(7, 3, 0, "combo")
        writer.tap(8, 4)
        writer.menuPick(9, 5, 0, 3)
        writer.menuClose(9, 5, 1)
        writer.textEdit(10, 6, 0, generation = 12, selectionStart = 1, selectionEnd = 4, text = "draft")
        writer.submit(10, 6, 1, "draft")
        writer.cancel(10, 6, 2)
        writer.focus(10, 6, 3, false)
        writer.command(10, 6, 4, "moveUp:")
        writer.size(11, 7, 0, 52f, 32f)
        writer.color(12, 8, 0, 0xff336699.toInt())
        writer.a11yAction(901, A11yAction.SET_TEXT, "typed")
        return writer.finish()
    }

    private fun unicodeEvents(writer: EventWriter): ByteBuffer {
        writer.text(20, 1, 0, "日本語 👩‍👩‍👧 é")
        writer.text(20, 1, 0, "a\uD800b")
        writer.text(20, 1, 0, "")
        return writer.finish()
    }

    private fun checkEventGolden(name: String, buffer: ByteBuffer) {
        val bytes = bytesOf(buffer)
        if (writingGoldens) {
            goldenDir().mkdirs()
            File(goldenDir(), name).writeBytes(bytes)
            return
        }
        assertArrayEquals(resource(name), bytes, "$name drifted; rerun with NG_WRITE_GOLDEN=1 and run the Rust tests")
    }

    @Test
    fun eventGoldensMatchTheWriter() {
        checkEventGolden("events-all-kinds.bin", allKinds(EventWriter()))
        checkEventGolden("events-unicode.bin", unicodeEvents(EventWriter()))
    }

    @Test
    fun eventHeaderCarriesMagicVersionCountAndSequence() {
        val buffer = allKinds(EventWriter())
        assertEquals(
            listOf(Wire.EVENT_MAGIC, Wire.VERSION, 0, 15, 1),
            listOf(buffer.getInt(0), buffer.getShort(4).toInt(), buffer.getShort(6).toInt(), buffer.getInt(8), buffer.getInt(12)),
        )
    }

    @Test
    fun eventWriterGrowsWithoutChangingTheBytes() {
        assertArrayEquals(bytesOf(allKinds(EventWriter(4096))), bytesOf(allKinds(EventWriter(1))))
    }

    @Test
    fun eventWriterReusesItsBufferAfterReset() {
        val writer = EventWriter(4096)
        val first = allKinds(writer)
        writer.reset()
        val second = writer.apply { tap(1, 1) }.finish()
        assertSame(first, second)
    }

    @Test
    fun eventWriterLetsGoOfAHugePasteOnceDelivered() {
        val writer = EventWriter()
        writer.textEdit(1, 1, 0, 1, 0, 0, "x".repeat(8 shl 20))
        writer.finish()
        assertTrue(writer.buffer.capacity() > 8 shl 20)
        writer.reset()
        assertEquals(1024, writer.buffer.capacity())
        writer.tap(1, 1)
        assertEquals(1, writer.finish().getInt(8))
    }

    @Test
    fun eventWriterCountsSequencesAcrossFlushes() {
        val writer = EventWriter()
        writer.finish()
        writer.reset()
        assertEquals(2, writer.finish().getInt(12))
    }

    @Test
    fun eventWriterStartsEmptyAfterReset() {
        val writer = EventWriter()
        writer.tap(1, 1)
        writer.reset()
        assertEquals(true to Wire.EVENT_HEADER_LEN, writer.isEmpty to writer.finish().limit())
    }

    @Test
    fun eventChannelsOutsideU16AreRejected() {
        assertThrows<IllegalArgumentException> { EventWriter().tap(1, 1, 0x10000) }
    }
}
