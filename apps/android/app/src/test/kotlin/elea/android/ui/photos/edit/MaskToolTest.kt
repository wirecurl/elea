package elea.android.ui.photos.edit

import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.SaverScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import elea.core.BrushStroke
import elea.core.CropGrip
import elea.core.MOST_MASKS
import elea.core.Mask
import elea.core.MaskKind
import elea.core.PhotoDraft
import elea.core.PhotoSize
import elea.core.Place
import elea.engine.MASK_SETTINGS
import elea.engine.MaskGrip
import elea.engine.Setting
import elea.engine.with
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MaskToolTest {
    private val state =
        EditorState(Step(PhotoDraft(PhotoSize(4000, 3000)))).also { it.stage = Rect(0f, 0f, 400f, 300f) }
    private val tool = MaskTool(state).also { it.isOpen = true }
    private val reach = MaskReach(handle = 28f, line = 20f, gap = 32f)
    private val map get() = StageMap(state.draft, state.placement)
    private val shape get() = checkNotNull(tool.shapeOn(map, reach.gap))

    private fun held(at: Offset) = shape.heldAt(at, checkNotNull(tool.mask), map, reach)?.grip

    /** A finger goes along these points. */
    private fun swipe(
        points: List<Offset>,
        isCancelled: Boolean = false,
    ) {
        val stroke = checkNotNull(tool.strokeAt(points.first(), map, reach))
        stroke.begin(points.first())
        points.forEach { stroke.move(it, isSure = true) }
        if (isCancelled) stroke.cancel() else stroke.end()
    }

    /** As it comes back after a lock or a turn of the screen. */
    private fun <T : Any, S : Any> Saver<T, S>.reopened(value: T): T =
        checkNotNull(restore(checkNotNull(with(this) { SaverScope { true }.save(value) })))

    private fun assertNear(
        expected: Offset,
        actual: Offset,
    ) = assertTrue("$actual", (expected - actual).getDistance() < 0.5f)

    @Test
    fun `the sliders are those of a mask`() {
        assertEquals(MASK_SETTINGS, MaskPart.entries.mapNotNull { it.setting })
        tool.add(MaskKind.GRADIENT)
        assertFalse(MaskPart.FEATHER in tool.parts)
        tool.add(MaskKind.CIRCLE)
        tool.choose(MaskPart.FEATHER)
        assertEquals(MaskPart.FEATHER, tool.part)
        tool.choose(0)
        assertEquals("a gradient has no edge", MaskPart.EXPOSURE, tool.part)
    }

    @Test
    fun `a new mask is chosen and shows where it is`() {
        assertEquals(-1, tool.index)
        assertNull(tool.area)
        tool.add(MaskKind.CIRCLE)
        tool.add(MaskKind.GRADIENT)
        tool.add(MaskKind.CIRCLE)
        assertEquals(2, tool.index)
        assertEquals(listOf(1, 1, 2), tool.names.map { it.number })
        assertEquals(tool.mask, tool.area?.mask)
        tool.isOpen = false
        assertNull("nobody looks", tool.area)
    }

    @Test
    fun `there are no more masks than a photo may have`() {
        repeat(MOST_MASKS + 1) { tool.add(MaskKind.CIRCLE) }
        tool.duplicate()
        tool.beginBrush()
        assertEquals(MOST_MASKS, state.masks.size)
        assertFalse(tool.canAdd || tool.paints)
        assertEquals(MOST_MASKS - 1, tool.index)
    }

    @Test
    fun `a mask is inverted, duplicated and deleted, each a step`() {
        tool.add(MaskKind.GRADIENT)
        tool.invert()
        tool.duplicate()
        assertEquals(listOf(true, true) to 1, state.masks.map { it.inverted } to tool.index)
        tool.delete()
        assertEquals(1 to 0, state.masks.size to tool.index)
        tool.delete()
        assertEquals(-1, tool.index)
        repeat(5) { state.undo() }
        assertFalse(state.canUndo)
        assertNull("what it was about is gone", tool.mask)
    }

    @Test
    fun `a finger takes hold of the closest handle, or else of a line`() {
        tool.add(MaskKind.GRADIENT)
        val (whole, from, to) = shape.handles.map { it.at }
        assertNear(Offset(200f, 45f), from)
        assertNear(Offset(200f, 180f), to)
        assertEquals(MaskGrip.WHOLE, held(whole + Offset(10f, -20f)))
        assertEquals(MaskGrip.FROM, held(from + Offset(20f, 5f)))
        assertEquals("a line goes all the way across", MaskGrip.TO, held(to + Offset(-150f, 15f)))
        assertNull(held(Offset(20f, 280f)))
    }

    @Test
    fun `a circle is held by its edge, its sides and what turns it`() {
        tool.add(MaskKind.CIRCLE)
        val middle = Offset(200f, 150f)
        assertNear(middle + Offset(0f, -75f - 32f), shape.handles.last().at)
        assertEquals(MaskGrip.TOP, held(middle + Offset(5f, -110f)))
        assertEquals(MaskGrip.WIDTH, held(middle + Offset(-80f, 0f)))
        assertEquals(MaskGrip.HEIGHT, held(middle + Offset(0f, 80f)))
        assertEquals(MaskGrip.EDGE, held(middle + Offset(55f, 55f)))
        assertNull("within it a swipe changes the value", held(middle + Offset(32f, 32f)))
        swipe(listOf(middle + Offset(0f, -107f), middle + Offset(107f, 0f)))
        assertEquals(90.0, checkNotNull(tool.mask?.circle).angle, 0.1)
    }

    @Test
    fun `what is dragged goes with the finger in one step, and stays if that is taken back`() {
        tool.add(MaskKind.GRADIENT)
        val start = shape.handles.first().at
        val before = state.trail
        swipe(listOf(start + Offset(5f, 5f), start + Offset(45f, 25f)), isCancelled = true)
        assertEquals(before, state.trail)
        swipe(listOf(start + Offset(5f, 5f), start + Offset(20f, 5f), start + Offset(45f, 25f)))
        assertNear(start + Offset(40f, 20f), shape.handles.first().at)
        assertEquals(before.steps.size + 1, state.trail.steps.size)
        assertFalse(tool.reshapes)
    }

    @Test
    fun `a finger holds nothing any more once its mask was undone`() {
        tool.add(MaskKind.GRADIENT)
        val other = state.masks
        tool.add(MaskKind.CIRCLE)
        val circle = checkNotNull(tool.mask)
        val start = shape.handles.first().at
        val stroke = checkNotNull(tool.strokeAt(start, map, reach))
        stroke.begin(start)
        stroke.move(start + Offset(20f, 5f), isSure = true)
        repeat(2) { state.undo() }
        stroke.move(start + Offset(40f, 5f), isSure = true)
        assertEquals("the other mask stays as it is", other, state.masks)
        state.undo()
        assertEquals("nor does a slider that is still held", emptyList<Mask>(), tool.with(circle).masks)
        stroke.end()
        assertEquals(emptyList<Mask>(), state.masks)
        assertFalse(tool.reshapes)
    }

    @Test
    fun `it follows the finger on a photo that is turned, cropped, tilted and mirrored`() {
        val draft =
            state.draft
                .turned(1)
                .flipped()
                .straightenedTo(7.0)
                .dragged(CropGrip(1, 1), -500.0, -700.0)
        state.change(draft)
        for (kind in listOf(MaskKind.GRADIENT, MaskKind.CIRCLE)) {
            tool.add(kind)
            val start = shape.handles.first().at
            swipe(listOf(start, start + Offset(-30f, 12f)))
            assertNear(start + Offset(-30f, 12f), shape.handles.first().at)
        }
    }

    @Test
    fun `a photo point leads to the screen and back`() {
        state.change(state.draft.turned(3).straightenedTo(-4.0))
        val place = Place(0.31, 0.42)
        val back = map.placeAt(map.pointOf(place))
        assertEquals(place.x, back.x, 1e-4)
        assertEquals(place.y, back.y, 1e-4)
        assertEquals(4000.0 * state.placement.scale, map.longAt(Offset(100f, 100f)), 0.5)
    }

    @Test
    fun `the first stroke makes a mask, and further ones belong to it`() {
        tool.beginBrush()
        assertTrue(tool.paints && tool.begins)
        assertEquals("nothing is painted yet", null to 0, tool.area to tool.index)
        swipe(listOf(Offset(100f, 100f), Offset(200f, 100f)))
        val mask = checkNotNull(tool.mask)
        assertEquals(MaskKind.BRUSH to 1, mask.kind to mask.strokes.size)
        assertEquals(Place(0.25, 0.25), mask.strokes[0].points.first())
        assertTrue(tool.paints)
        tool.change(tool.brush.copy(erases = true, softness = 10.0))
        swipe(listOf(Offset(150f, 100f)))
        assertEquals(listOf(false, true), tool.mask?.strokes?.map { it.erases })
        assertEquals(
            "a dab",
            1,
            tool.mask
                ?.strokes
                ?.get(1)
                ?.points
                ?.size,
        )
        state.undo()
        assertEquals(mask, tool.mask)
        state.undo()
        assertTrue("the next stroke begins it anew", tool.begins && tool.paints)
        state.redo()
        assertEquals(mask to false, tool.mask to tool.begins)
    }

    @Test
    fun `a first stroke that is undone leaves the other masks alone`() {
        tool.add(MaskKind.CIRCLE)
        tool.beginBrush()
        swipe(listOf(Offset(100f, 100f), Offset(200f, 100f)))
        state.undo()
        swipe(listOf(Offset(100f, 150f), Offset(200f, 150f)))
        assertEquals(listOf(0, 1), state.masks.map { it.strokes.size })
    }

    @Test
    fun `a stroke shows while it is drawn, and is gone if a second finger lands`() {
        tool.add(MaskKind.CIRCLE)
        tool.paint(true)
        tool.showArea(false)
        val stroke = checkNotNull(tool.strokeAt(Offset(10f, 10f), map, reach))
        stroke.begin(Offset(10f, 10f))
        stroke.move(Offset(60f, 10f), isSure = false)
        assertEquals(
            2,
            tool.area
                ?.stroke
                ?.path
                ?.size,
        )
        assertEquals(Offset(60f, 10f), tool.stroke?.finger?.at)
        val steps = state.trail.steps.size
        stroke.cancel()
        assertNull(tool.stroke)
        assertEquals(steps, state.trail.steps.size)
    }

    @Test
    fun `nothing is painted where no further stroke fits`() {
        val dab = BrushStroke(0.1, 50.0, points = listOf(Place(0.5, 0.5)))
        state.change(listOf(Mask(strokes = List(100) { dab })))
        tool.paint(true)
        assertEquals(0, tool.room)
        assertNull(tool.strokeAt(Offset(10f, 10f), map, reach))
    }

    @Test
    fun `the area makes way for light and colour, but not for what moves it`() {
        tool.add(MaskKind.CIRCLE)
        assertNotNull(tool.area)
        state.begin()
        state.show(tool.with(checkNotNull(tool.mask).with(Setting.EXPOSURE, 1.0)))
        assertNull(tool.area)
        state.end()
        tool.showArea(false)
        assertNull(tool.area)
        tool.choose(MaskPart.BRIGHTNESS)
        state.begin()
        assertNotNull("it is what the slider changes", tool.area)
        state.compares = true
        assertNull(tool.area)
    }

    @Test
    fun `a mask that is half painted goes on when the editor comes back`() {
        tool.beginBrush()
        swipe(listOf(Offset(100f, 100f), Offset(200f, 100f)))
        swipe(listOf(Offset(100f, 150f), Offset(200f, 150f)))
        val painted = checkNotNull(tool.mask)
        checkNotNull(tool.strokeAt(Offset(50f, 50f), map, reach)).begin(Offset(60f, 50f))

        val again = EditorState.Saver.reopened(state).also { it.stage = state.stage }
        val brush = MaskTool.saver(again).reopened(tool)
        assertEquals(painted to true, brush.mask to brush.paints)
        assertNull("the finger is gone, and its stroke with it", brush.stroke)
        checkNotNull(brush.strokeAt(Offset(100f, 200f), StageMap(again.draft, again.placement), reach)).run {
            begin(Offset(150f, 200f))
            end()
        }
        val mask = again.masks.single()
        assertEquals(painted.strokes, mask.strokes.dropLast(1))
        repeat(3) { again.undo() }
        assertTrue("the next stroke begins it anew", brush.begins && again.masks.isEmpty())
    }

    @Test
    fun `what is chosen comes back`() {
        repeat(3) { tool.add(MaskKind.GRADIENT) }
        tool.choose(1)
        tool.choose(MaskPart.SHADOWS)
        tool.paint(true)
        tool.change(tool.brush.copy(size = 20.0))
        val back = MaskTool.saver(state).reopened(tool)
        assertEquals(1 to MaskPart.SHADOWS, back.index to back.part)
        assertEquals(tool.brush to true, back.brush to back.paints)
    }
}
