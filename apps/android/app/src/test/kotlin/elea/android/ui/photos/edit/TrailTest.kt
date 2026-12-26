package elea.android.ui.photos.edit

import elea.core.CropRatio
import elea.core.Gradient
import elea.core.Mask
import elea.core.PhotoDraft
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.core.Place
import elea.engine.Colour
import elea.engine.Setting
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class TrailTest {
    private val lenient = Json { ignoreUnknownKeys = true }
    private val start = PhotoDraft(PhotoSize(4000, 3000))

    /** The photo straightened by so many [degrees]. */
    private fun at(degrees: Int) = Step(start.straightenedTo(degrees.toDouble()))

    private fun trail(vararg degrees: Int) = degrees.fold(Trail(Step(start))) { trail, to -> trail.with(at(to)) }

    private val sky = Mask(Gradient(Place(0.5, 0.1), Place(0.5, 0.4)))

    private val Trail.degrees get() = steps.map { it.draft.straighten.toInt() }

    @Test
    fun `going back only moves, and what is done then follows the step gone back to`() {
        val back = trail(1, 2, 3).undone().undone()
        assertEquals(listOf(0, 1, 2, 3) to 1, back.degrees to back.at)
        assertEquals("what was left behind stays", back.steps, back.to(3).steps)

        val on = back.with(at(9))
        assertEquals(listOf(0, 1, 2, 3, 1, 9) to 5, on.degrees to on.at)
        assertFalse(on.canRedo)
        assertEquals(
            "an undo passes by what was left behind",
            1,
            on
                .undone()
                .shown.draft.straighten
                .toInt(),
        )
        val first = on.undone().undone()
        assertFalse(first.canUndo)
        assertEquals("a redo leads the same way", on, first.redone().redone())
    }

    @Test
    fun `any step can be gone to, which an undo leads on from`() {
        val trail = trail(1, 2, 3).undone()
        val there = trail.to(1)
        assertEquals(
            1,
            there.shown.draft.straighten
                .toInt(),
        )
        assertFalse("the way ahead is another one", there.canRedo)
        assertEquals(0, there.undone().at)
        assertSame("it is there already", trail, trail.to(2))
        assertSame(
            trail(1)
                .undone()
                .undone()
                .steps
                .first()
                .draft,
            start,
        )
    }

    @Test
    fun `what changes nothing on the photo is no step`() {
        val square = Step(checkNotNull(start.with(CropRatio.ORIGINAL)))
        val trail = trail(1).undone().with(square)
        assertEquals(2 to 0, trail.steps.size to trail.at)
        assertEquals("but the ratio is kept", square, trail.shown)
        assertTrue(trail.canRedo)
    }

    @Test
    fun `a mask is a step, also while it changes nothing yet`() {
        val trail = trail(1).with(at(1).copy(masks = listOf(sky)))
        assertEquals(3, trail.steps.size)
        assertFalse(Step(start, masks = listOf(sky)).isOriginal)
        assertEquals(
            listOf(sky),
            trail
                .with(at(1))
                .undone()
                .shown.masks,
        )
    }

    @Test
    fun `a step is told to the server and read back as it was`() {
        val size = PhotoSize(4000, 3000)
        val step = Step(start.turned(1).straightenedTo(-2.5), Colour.PLAIN.with(Setting.TINT, 7.0), listOf(sky))
        assertTrue(Step.of(step.stage, size).isLike(step))
        val sent = Json.parseToJsonElement(Trail(Step(start)).with(at(1)).with(step).toSend()).jsonArray
        assertEquals(2, sent.size)
        val edit = checkNotNull(sent.last().jsonObject["edit"]).toString()
        assertEquals(step.draft.edit, lenient.decodeFromString<PhotoEdit>(edit))
        assertTrue(edit, "\"tint\":7.0" in edit && "\"to\":[0.5,0.4]" in edit)
    }

    @Test
    fun `the oldest steps go first, but not the photo as it was opened`() {
        val trail = (1..260).fold(Trail(Step(start))) { trail, to -> trail.with(at(to % 40 + 1)) }
        assertEquals(200 to 199, trail.steps.size to trail.at)
        assertEquals(start, trail.steps.first().draft)
        assertTrue(trail.before.withIndex().all { (step, before) -> before == maxOf(step - 1, 0) })

        val back = (1..198).fold(trail) { it, _ -> it.undone() }
        assertEquals(1, back.at)
        val on = back.with(at(45)).with(at(44))
        assertEquals("two came with going back", 200, on.steps.size)
        assertEquals(
            "what an undo led to is gone, so it is the photo as it was opened",
            45,
            on
                .undone()
                .shown.draft.straighten
                .toInt(),
        )
        assertTrue(generateSequence(on) { if (it.canUndo) it.undone() else null }.last().at == 0)
    }
}
