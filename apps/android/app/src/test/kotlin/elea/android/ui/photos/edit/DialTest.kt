package elea.android.ui.photos.edit

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import elea.core.PhotoDraft
import elea.core.PhotoSize
import elea.engine.Setting
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class DialTest {
    private val state = EditorState(Step(PhotoDraft(PhotoSize(4000, 3000))))
    private val turns = mutableListOf<Boolean>()
    private val ticks = mutableListOf<HapticFeedbackType>()

    /** From one end to the other by 200 pixels. */
    private fun stroke(setting: Setting = Setting.CONTRAST): DialStroke {
        val amount = Amount(state.colour[setting], "", setting.range, setting.step, setting.neutral)
        val dial = Dial("", amount) { state.now.copy(colour = state.colour.with(setting, it)) }
        return DialStroke(state, dial, width = 200f, density = 1f, turns::add, ticks::add)
    }

    private val contrast get() = state.colour[Setting.CONTRAST]

    @Test
    fun `the way to the side turns it, and all of that is one step`() {
        val stroke = stroke()
        stroke.begin(Offset(50f, 100f))
        assertEquals("not where the finger is counts, but how far it goes", 0.0, contrast, 0.0)
        (1..30).forEach { stroke.move(Offset(50f + it, 100f), isSure = true) }
        assertEquals(30.0, contrast, 0.0)
        assertEquals(listOf(true), turns)
        stroke.end()
        assertEquals(listOf(true, false), turns)
        assertEquals(2, state.trail.steps.size)
        state.undo()
        assertEquals(0.0, contrast, 0.0)
    }

    @Test
    fun `it goes on from where it was, and back from an end at once`() {
        state.change(state.colour.with(Setting.CONTRAST, 90.0))
        val stroke = stroke()
        stroke.begin(Offset.Zero)
        stroke.move(Offset(500f, 0f), isSure = true)
        assertEquals(100.0, contrast, 0.0)
        stroke.move(Offset(490f, 0f), isSure = true)
        assertEquals(90.0, contrast, 0.0)
    }

    @Test
    fun `further up or down it goes in finer steps, without a jump`() {
        val stroke = stroke()
        stroke.begin(Offset(0f, 300f))
        stroke.move(Offset(40f, 300f), isSure = true)
        stroke.move(Offset(40f, 300f - 112f), isSure = true)
        assertEquals(40.0, contrast, 0.0)
        stroke.move(Offset(60f, 300f - 112f), isSure = true)
        assertEquals(50.0, contrast, 0.0)
        // Less than a step at a time adds up.
        repeat(8) { stroke.move(Offset(60f + (it + 1) / 2f, 300f - 112f), isSure = true) }
        assertEquals(52.0, contrast, 0.0)
    }

    @Test
    fun `how fine it is grows with the distance, but not without end`() {
        assertEquals(1f, finenessAt(0f))
        assertEquals("a thumb goes in an arc", 1f, finenessAt(48f))
        assertEquals(0.5f, finenessAt(112f))
        assertEquals(0.25f, finenessAt(240f))
        assertEquals(0.125f, finenessAt(5000f))
    }

    @Test
    fun `a finger feels the middle and the ends`() {
        val stroke = stroke()
        stroke.begin(Offset.Zero)
        (1..100).forEach { stroke.move(Offset(it.toFloat(), 0f), isSure = true) }
        assertEquals(19, ticks.count { it == HapticFeedbackType.SegmentFrequentTick })
        assertEquals("the end", HapticFeedbackType.SegmentTick, ticks.last())
        ticks.clear()
        (99 downTo 0).forEach { stroke.move(Offset(it.toFloat(), 0f), isSure = true) }
        assertEquals("the middle", HapticFeedbackType.SegmentTick, ticks.last())
    }

    @Test
    fun `it turns nothing any more once it was undone`() {
        val stroke = stroke()
        stroke.begin(Offset.Zero)
        stroke.move(Offset(30f, 0f), isSure = true)
        state.undo()
        stroke.move(Offset(60f, 0f), isSure = true)
        stroke.end()
        assertEquals(0.0, contrast, 0.0)
        assertFalse(state.canUndo)
        assertEquals(listOf(true, false), turns)
    }

    @Test
    fun `one that was none leaves nothing`() {
        state.change(state.colour.with(Setting.TINT, 10.0))
        val before = state.trail
        val stroke = stroke()
        stroke.begin(Offset.Zero)
        (1..50).forEach { stroke.move(Offset(it.toFloat(), 0f), isSure = false) }
        assertEquals("before that is known nothing is felt", emptyList<HapticFeedbackType>(), ticks)
        stroke.cancel()
        assertEquals(before, state.trail)
        assertEquals(emptyList<HapticFeedbackType>(), ticks)
        assertFalse(state.isMoving)
        assertEquals(listOf(true, false), turns)
    }
}
