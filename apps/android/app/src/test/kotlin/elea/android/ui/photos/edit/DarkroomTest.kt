package elea.android.ui.photos.edit

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Matrix
import androidx.compose.runtime.BroadcastFrameClock
import elea.core.Gradient
import elea.core.Mask
import elea.core.PhotoDraft
import elea.core.PhotoSize
import elea.core.Place
import elea.engine.Colour
import elea.engine.LookTable
import elea.engine.Setting
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

@OptIn(ExperimentalCoroutinesApi::class)
class DarkroomTest {
    private data class Drawn(
        val exposure: Double,
        val isExact: Boolean = false,
    ) : Shown {
        override fun drawOn(
            canvas: Canvas,
            matrix: Matrix,
            size: PhotoSize,
            scale: Float,
        ) = Unit
    }

    private data class Masked(
        val masks: List<Mask>,
    ) : Shown {
        override fun drawOn(
            canvas: Canvas,
            matrix: Matrix,
            size: PhotoSize,
            scale: Float,
        ) = Unit
    }

    private class Fake : Developer {
        val made = mutableListOf<Drawn>()
        var prepared = 0
        var isClosed = false

        override fun prepareDetail() {
            prepared += 1
        }

        override fun develop(
            recipe: Recipe,
            table: LookTable?,
            isExact: Boolean,
        ): Shown? {
            val (colour, masks) = recipe
            if (masks.isNotEmpty()) return Masked(masks)
            val drawn = Drawn(colour[Setting.EXPOSURE], isExact)
            made += drawn
            val lacksTable = LookTable.neededBy(colour.adjustments) != table?.sha256
            return drawn.takeIf { it.exposure < 5 && !lacksTable }
        }

        override fun draw(area: MaskArea): Bitmap = error("nobody asks for one")

        override fun close() {
            isClosed = true
        }
    }

    private val plain = Drawn(0.0)

    /** What the phone has of the tables of looks, and what the server has. */
    private val here = mutableMapOf<String, ByteArray>()
    private val there = mutableMapOf<String, ByteArray>()
    private val developer = Fake()
    private var opened = 0
    private val frames = BroadcastFrameClock()
    private val colours = MutableStateFlow(Colour.PLAIN)

    private suspend fun find(
        sha256: String,
        fetch: Boolean,
    ): ByteArray? {
        if (fetch) {
            delay(1000)
            there[sha256]?.let { here[sha256] = it }
        }
        return here[sha256]
    }

    private fun exposure(stops: Double) = Colour.PLAIN.with(Setting.EXPOSURE, stops)

    private fun TestScope.darkroom(): Darkroom {
        val room =
            Darkroom(plain, ::find, StandardTestDispatcher(testScheduler)) {
                opened += 1
                developer
            }
        backgroundScope.launch(frames) { room.develop(colours.map(::Recipe)) }
        runCurrent()
        return room
    }

    private fun TestScope.frame() {
        frames.sendFrame(0)
        runCurrent()
    }

    @Test
    fun `a photo without light and colour is shown as it is, at no cost`() =
        runTest {
            val room = darkroom()
            assertSame(plain, room.shown)
            advanceTimeBy(1000)
            assertFalse(room.isLacking)
            assertEquals(0, opened)
        }

    @Test
    fun `what detail needs is there before the first change once it is expected`() =
        runTest {
            val room = darkroom()
            assertEquals(0, developer.prepared)
            room.expectDetail()
            room.expectDetail()
            runCurrent()
            assertEquals(1, developer.prepared)
            assertSame(plain, room.shown)
            assertEquals(emptyList<Drawn>(), developer.made)
        }

    @Test
    fun `it follows the finger roughly, frame by frame, and is exact once that rests`() =
        runTest {
            colours.value = exposure(0.5)
            val room = darkroom()
            assertEquals(Drawn(0.5), room.shown)
            listOf(1.0, 1.5, 2.0).forEach {
                colours.value = exposure(it)
                runCurrent()
            }
            assertEquals("the screen has yet to show the last one", listOf(Drawn(0.5)), developer.made)
            frame()
            assertEquals("those between are left out", Drawn(2.0), room.shown)
            assertEquals(2, developer.made.size)
            advanceTimeBy(140)
            assertEquals(Drawn(2.0), room.shown)
            advanceTimeBy(20)
            assertEquals(Drawn(2.0, isExact = true), room.shown)

            frame()
            colours.value = Colour.PLAIN
            runCurrent()
            assertSame(plain, room.shown)
            assertEquals(1, opened)
        }

    @Test
    fun `with more of the photo it is exact once more`() =
        runTest {
            val pixels = MutableStateFlow(0)
            colours.value = exposure(1.0)
            val room = Darkroom(plain, ::find, StandardTestDispatcher(testScheduler)) { developer }
            backgroundScope.launch(frames) { room.develop(colours.map(::Recipe), pixels) }
            advanceTimeBy(200)
            assertEquals(1, developer.made.count { it.isExact })
            pixels.value = 1
            advanceTimeBy(200)
            assertEquals(Drawn(1.0, isExact = true), room.shown)
            assertEquals(2, developer.made.count { it.isExact })
        }

    @Test
    fun `an exact one that comes too late is not shown`() =
        runTest {
            colours.value = exposure(1.0)
            val slow =
                object : Developer by developer {
                    override fun develop(
                        recipe: Recipe,
                        table: LookTable?,
                        isExact: Boolean,
                    ): Shown? {
                        // The finger moves on while it is drawn.
                        if (isExact && recipe.colour == exposure(1.0)) {
                            colours.value = exposure(3.0)
                            runCurrent()
                        }
                        return developer.develop(recipe, table, isExact)
                    }
                }
            val room = Darkroom(plain, ::find, StandardTestDispatcher(testScheduler)) { slow }
            backgroundScope.launch(frames) { room.develop(colours.map(::Recipe)) }
            runCurrent()
            frame()
            advanceTimeBy(160)
            assertEquals(Drawn(3.0), room.shown)
        }

    @Test
    fun `what cannot be drawn is shown plain, and said`() =
        runTest {
            val room = darkroom()
            colours.value = exposure(5.0)
            frame()
            assertSame(plain, room.shown)
            assertTrue(room.isLacking)
            colours.value = exposure(4.0)
            frame()
            assertFalse(room.isLacking)
        }

    @Test
    fun `the table of an imported look comes from the server once the finger rests, and until then the rest shows`() =
        runTest {
            val sha256 = "ab".repeat(32)
            there[sha256] = table()
            val look = """{"look":{"name":"Swap","lut":"$sha256","strength":100.0},"exposure":%s}"""
            colours.value = Colour.of("""{"adjustments":${look.format("1.0")}}""")
            val room = darkroom()
            assertEquals(Drawn(1.0), room.shown)
            assertTrue(room.isLacking)
            advanceTimeBy(1100)
            assertTrue(room.isLacking)
            advanceTimeBy(100)
            assertEquals(Drawn(1.0, isExact = true), room.shown)
            assertFalse(room.isLacking)

            frame()
            colours.value = Colour.of("""{"adjustments":${look.format("2.0")}}""")
            runCurrent()
            assertEquals("now the phone has it", Drawn(2.0) to false, room.shown to room.isLacking)
        }

    /** Of a look that changes nothing. */
    private fun table(): ByteArray {
        val corners = (0..7).flatMap { listOf(it and 1, it shr 1 and 1, it shr 2 and 1) }
        val numbers = listOf(0, 0, 0, 1, 1, 1) + corners
        val bytes = ByteBuffer.allocate(12 + numbers.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        bytes.put("ELUT".toByteArray()).putInt(3).putInt(2)
        numbers.forEach { bytes.putFloat(it.toFloat()) }
        return bytes.array()
    }

    @Test
    fun `a photo without light and colour of its own is drawn where a mask gives it some`() =
        runTest {
            val mask = Mask(Gradient(Place(0.5, 0.1), Place(0.5, 0.4)), adjustments = mapOf("exposure" to 1.0))
            val still = Step(PhotoDraft(PhotoSize(400, 300)), masks = listOf(mask.copy(adjustments = emptyMap())))
            assertTrue("one that changes nothing yet is not worth it", still.recipe.isPlain)
            val room = Darkroom(plain, ::find, StandardTestDispatcher(testScheduler)) { developer }
            val step = still.copy(masks = still.masks + mask)
            backgroundScope.launch(frames) { room.develop(flowOf(step.recipe)) }
            runCurrent()
            assertEquals(Masked(listOf(mask)), room.shown)
        }

    @Test
    fun `nothing is left open`() =
        runTest {
            val room = Darkroom(plain, ::find, StandardTestDispatcher(testScheduler)) { developer }
            assertNull(room.shown)
            colours.value = exposure(1.0)
            val work = backgroundScope.launch(frames) { room.develop(colours.map(::Recipe)) }
            runCurrent()
            assertFalse(developer.isClosed)
            work.cancel()
            runCurrent()
            assertTrue(developer.isClosed)
        }

    @Test
    fun `the shader changes light by its place with the numbers of the server`() {
        val constant = Regex("""const (?:float )?([A-Z_]+)(?:: f(?:32|64))? = (-?[0-9.]+);""")

        fun constants(path: String) =
            constant.findAll(File(path).readText()).associate { it.groupValues[1] to it.groupValues[2].toFloat() }
        val server =
            listOf("color/src/even", "color/src/grid", "color/src/detail", "color/src/local", "color/src/brightness")
                .plus("protocol/src/adjustments")
                .map { constants("../../../crates/$it.rs") }
                .reduce { all, more ->
                    assertEquals("a name for two numbers", emptySet<String>(), all.keys intersect more.keys)
                    all + more
                }
        val shader = constants("src/main/res/raw/develop.agsl")
        assertEquals(22, shader.size)
        assertEquals(server.filterKeys { it in shader }, shader)
    }
}
