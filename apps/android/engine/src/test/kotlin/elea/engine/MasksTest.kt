package elea.engine

import elea.core.BrightnessRange
import elea.core.BrushStroke
import elea.core.Circle
import elea.core.Gradient
import elea.core.Mask
import elea.core.MaskKind
import elea.core.Place
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

private const val WIDTH = 400
private const val HEIGHT = 300
private const val ALL = """{"left":0.0,"top":0.0,"width":1.0,"height":1.0}"""
private const val PLAIN = """{"mirrored":false,"quarterTurns":0,"straighten":0.0,"crop":$ALL}"""

class MasksTest {
    private val whole = Rows(0, HEIGHT, WIDTH, HEIGHT)

    /** Dark on its left, bright on its right, and a little yellow. */
    private val photo =
        ByteArray(WIDTH * HEIGHT * 4) {
            val isDark = it / 4 % WIDTH < WIDTH / 2
            when (it % 4) {
                3 -> 255
                2 -> if (isDark) 30 else 180
                else -> if (isDark) 40 else 210
            }.toByte()
        }

    /** The upper half of a photo. */
    private val upper = Mask(gradient = Gradient(Place(0.0, 0.3), Place(0.0, 0.4)))
    private val round = Mask(circle = Circle(Place(0.5, 0.375), Place(0.2, 0.1), feather = 50.0))
    private val stroke = BrushStroke(radius = 0.05, softness = 0.0, points = listOf(Place(0.2, 0.2), Place(0.6, 0.2)))

    private fun drawn(
        masks: List<Mask>,
        brightness: BrightnessMap? = null,
    ) = photo.copyOf().also { pixels ->
        MaskPlaces(WIDTH, HEIGHT).use { places ->
            val development =
                Development.of("{}", Space.SRGB, null, null, masks = PhotoMasks(masks, places, brightness))
            checkNotNull(development).use { it.draw(pixels, whole) }
        }
    }

    private fun ByteArray.at(
        x: Int,
        y: Int,
    ) = this[(y * WIDTH + x) * 4].toInt() and 0xff

    private fun Cells.at(
        x: Int,
        y: Int,
    ) = bytes[y * width + x].toInt() and 0xff

    private fun brightnessMap() = BrightnessMap(WIDTH, HEIGHT, Space.SRGB).also { it.add(photo, whole) }

    private fun assertNear(
        expected: Place,
        actual: Place,
    ) = assertTrue("$actual", abs(expected.x - actual.x) < 1e-6 && abs(expected.y - actual.y) < 1e-6)

    @Test
    fun `a mask changes its part of the photo alone, and nothing as long as it is neutral`() {
        assertArrayEquals(photo, drawn(listOf(upper, round)))
        val darker = drawn(listOf(upper.with(Setting.EXPOSURE, -1.0)))
        assertTrue(darker.at(300, 20) < 200)
        assertEquals(210, darker.at(300, 280))
    }

    @Test
    fun `a brightness range takes effect with the map of the photo`() {
        val bright =
            Mask(strokes = listOf(stroke), inverted = true)
                .with(Setting.EXPOSURE, -1.0)
                .copy(brightness = BrightnessRange(60.0, 100.0))
        assertArrayEquals("not without it", photo, drawn(listOf(bright)))
        brightnessMap().use { map ->
            val darker = drawn(listOf(bright), map)
            assertEquals(40, darker.at(20, 250))
            assertTrue(darker.at(380, 250) < 200)
            MaskPlaces(WIDTH, HEIGHT).use { places ->
                assertEquals(255, places.area(bright, null, null).at(20, 250))
                val area = places.area(bright, null, map)
                assertEquals(0 to 255, area.at(20, 250) to area.at(380, 250))
            }
            assertEquals(WIDTH to HEIGHT, map.texture().run { width to height })
        }
    }

    @Test
    fun `there is a table for the photo and for each mask that changes something`() {
        MaskPlaces(WIDTH, HEIGHT).use { places ->
            val masks = PhotoMasks(listOf(round, upper.with(Setting.CONTRAST, 50.0)), places, null)
            checkNotNull(Development.of("{}", Space.SRGB, null, null, masks = masks)).use {
                assertFalse(it.texture().texels.contentEquals(it.texture(1).texels))
                assertThrows(RuntimeException::class.java) { it.texture(2) }
            }
        }
    }

    @Test
    fun `a stroke shows where it is while it is drawn as well as afterwards`() {
        MaskPlaces(WIDTH, HEIGHT).use { places ->
            val before = places.coverage(round)
            assertEquals(WIDTH to HEIGHT, before.width to before.height)
            val drawn = places.area(round, stroke, null)
            assertEquals(0 to 255, before.at(100, 80) to drawn.at(100, 80))
            assertArrayEquals(places.coverage(round.copy(strokes = listOf(stroke))).bytes, drawn.bytes)
        }
        val closed = MaskPlaces(WIDTH, HEIGHT).also { it.close() }
        assertThrows(RuntimeException::class.java) { closed.coverage(round) }
    }

    @Test
    fun `settings are added in their ranges and gone when they are neutral`() {
        val mask = round.with(Setting.EXPOSURE, -9.0).with(Setting.DEHAZE, 20.0)
        assertEquals(-5.0 to 20.0, mask[Setting.EXPOSURE] to mask[Setting.DEHAZE])
        assertTrue(mask.changesDetail && !mask.isNeutral)
        assertEquals(round, mask.with(Setting.EXPOSURE, 0.0).with(Setting.DEHAZE, 0.0))
        assertThrows(IllegalArgumentException::class.java) { round.with(Setting.VIBRANCE, 5.0) }
        for (setting in MASK_SETTINGS) {
            val value = setting.range.endInclusive
            assertFalse("$setting", photo.contentEquals(drawnWithMaps(upper.with(setting, value))))
        }
    }

    private fun drawnWithMaps(mask: Mask) =
        photo.copyOf().also { pixels ->
            DetailMap(WIDTH, HEIGHT, Space.SRGB).use { detail ->
                // Some haze and some texture.
                val rough = ByteArray(photo.size) { if (it % 4 == 3) -1 else (90 + it / 4 * 37 % 60).toByte() }
                detail.add(rough, whole)
                MaskPlaces(WIDTH, HEIGHT).use { places ->
                    val masks = PhotoMasks(listOf(mask), places, null)
                    checkNotNull(Development.of("{}", Space.SRGB, null, detail, masks = masks)).use {
                        it.draw(pixels, whole)
                    }
                }
            }
        }

    @Test
    fun `a new mask lies in what the crop leaves and is dragged by its grips`() {
        val right = PLAIN.replace(ALL, """{"left":0.5,"top":0.0,"width":0.5,"height":1.0}""")
        val circle = newMask(MaskKind.CIRCLE, right, WIDTH, HEIGHT)
        assertNear(Place(0.75, 0.375), checkNotNull(circle.circle).centre)
        assertThrows(IllegalArgumentException::class.java) { newMask(MaskKind.BRUSH, right, WIDTH, HEIGHT) }

        val painted = circle.copy(strokes = listOf(stroke), inverted = true)
        val moved = painted.dragged(MaskGrip.WHOLE, Place(0.5, 0.25))
        assertEquals(painted.copy(circle = checkNotNull(circle.circle).copy(centre = Place(0.5, 0.25))), moved)
        assertNear(
            Place(0.3, 0.25),
            Place(checkNotNull(moved.dragged(MaskGrip.WIDTH, Place(0.8, 0.3)).circle).radii.x, 0.25),
        )
        assertEquals(90.0, checkNotNull(moved.dragged(MaskGrip.TOP, Place(0.9, 0.25)).circle).angle, 1e-9)
        assertEquals(-10.0, checkNotNull(moved.turned(-10.0).circle).angle, 1e-9)
        val gradient = newMask(MaskKind.GRADIENT, PLAIN, WIDTH, HEIGHT)
        assertEquals(Place(0.1, 0.1), gradient.dragged(MaskGrip.FROM, Place(0.1, 0.1)).gradient?.from)
        assertEquals("a circle has no ends", circle, circle.dragged(MaskGrip.TO, Place(0.1, 0.1)))
    }

    @Test
    fun `the outline of a mask is where the turned photo has it`() {
        val straight = checkNotNull(upper.outline(PLAIN, WIDTH, HEIGHT))
        assertEquals(listOf(MaskGrip.WHOLE, MaskGrip.FROM, MaskGrip.TO), straight.grips.map { it.first })
        assertNear(Place(0.0, 120.0), straight.grips[1].second)
        assertEquals(3 to 0, straight.lines.size to straight.edges.size)
        val (left, right) = straight.lines[1].toList().sortedBy { it.x }
        assertNear(Place(-700.0, 120.0), left)
        assertNear(Place(700.0, 120.0), right)

        val turned = """{"mirrored":false,"quarterTurns":1,"straighten":0.0,"crop":$ALL}"""
        val circle = checkNotNull(round.outline(turned, WIDTH, HEIGHT))
        assertNear(Place(150.0, 200.0), circle.grips[0].second)
        assertNear("the left side is at the top", Place(150.0, 120.0), circle.grips[1].second)
        assertEquals(listOf(72, 72), circle.edges.map { it.size })
        assertNear(Place(0.7, 0.375), round.edgeTowards(Place(0.6, 0.375)))
        assertNull(Mask(strokes = listOf(stroke)).outline(PLAIN, WIDTH, HEIGHT))
    }

    private fun assertNear(
        message: String,
        expected: Place,
        actual: Place,
    ) = assertTrue("$message: $actual", abs(expected.x - actual.x) < 1e-6 && abs(expected.y - actual.y) < 1e-6)

    @Test
    fun `a brush paints finer where the photo is larger, and only as long as there is room`() {
        val brush = Brush(size = 50.0, softness = 30.0, erases = true)
        assertTrue(brush.radiusOn(4000.0) < brush.radiusOn(1000.0))
        val path = List(50) { Place(0.1 + it * 0.01, 0.2) }
        assertEquals(
            BrushStroke(0.05, 30.0, erases = true, listOf(path.first(), path.last())),
            brush.strokeAlong(path, 0.05, most = 100)?.let {
                it.copy(points = it.points.map { at -> Place(at.x, 0.2) })
            },
        )
        assertNull(brush.strokeAlong(emptyList(), 0.05, most = 100))
        assertNull(brush.strokeAlong(path, 0.05, most = 0))
        val masks = listOf(round, Mask(strokes = List(100) { stroke }))
        assertEquals(listOf(2800, 0, 2800), List(3) { Brush.roomIn(masks, it) })
    }

    @Test
    fun `the history tells what became of the masks and keeps them`() {
        val stages =
            listOf(
                emptyList(),
                listOf(round),
                listOf(round, round.copy(inverted = true)),
                listOf(round, round.copy(inverted = true).with(Setting.TINT, 12.0)),
                listOf(round, round.with(Setting.TINT, 12.0)),
                listOf(round.with(Setting.TINT, 12.0)),
            ).map { Stage(PLAIN, Colour.PLAIN.text, it, isKnown = true) }
        val second = MaskName(MaskKind.CIRCLE, 2)
        assertEquals(
            listOf(
                Phrase.MaskAdded(MaskName(MaskKind.CIRCLE, 1)),
                Phrase.MaskAdded(second),
                Phrase.MaskAmount(second, Setting.TINT.ordinal, 12.0),
                Phrase.MaskChanged(second),
                Phrase.MaskRemoved(MaskName(MaskKind.CIRCLE, 1)),
            ),
            Stage.words(stages, WIDTH, HEIGHT).drop(1).map { it.phrases.single() },
        )
        assertFalse(stages[1].isSame(stages[0]))
        assertEquals(second, stages[2].masks.nameOf(1))

        val steps = Stage.steps(stages.take(2), at = 1)
        assertTrue(steps, """"masks":[{"circle":""" in steps)
        val removed = Stage.steps(listOf(stages[1], stages[0]), at = 1)
        assertTrue("that there are none is said", """"masks":[]""" in removed)
        assertNotEquals(stages[1], stages[2])
    }

    @Test
    fun `a saved edit with masks is known, but not one with masks of a later version`() {
        fun entry(mask: String) =
            """{"id":1,"action":"edited","style":null,"createdAt":"2026-05-01T10:00:01Z","edit":
                {"mirrored":false,"quarterTurns":0,"straighten":0,"crop":$ALL,"masks":[$mask]}}"""
        val circle = """"circle":{"centre":[0.5,0.375],"radii":[0.2,0.1],"feather":50}"""
        for ((mask, isKnown) in listOf("{$circle}" to true, """{$circle,"sky":true}""" to false)) {
            History("""{"entries":[${entry(mask)}],"later":0}""", WIDTH, HEIGHT).use {
                assertEquals(mask, isKnown, it.versions.last().isKnown)
                assertEquals(listOf(round), it.stage(it.versions.lastIndex).masks)
            }
        }
    }
}
