package elea.android.ui.photos.edit

import elea.core.PhotoDraft
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.engine.Colour
import elea.engine.Setting
import elea.store.EditChange
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PhotoEditsTest {
    private val turned = PhotoEdit(quarterTurns = 1)
    private val brighter = Colour.PLAIN.with(Setting.EXPOSURE, 1.0)

    /** From a photo turned the other way to [edit] and [colour]. */
    private fun trail(
        edit: PhotoEdit,
        colour: Colour = Colour.PLAIN,
    ): Trail {
        val (from, to) = listOf(PhotoEdit(quarterTurns = 3), edit).map { PhotoDraft.of(it, PhotoSize(400, 300)) }
        return Trail(Step(from)).with(Step(to, colour))
    }

    private class Store : EditStore {
        val done = mutableListOf<String>()
        var changes = true
        var hasColour = true
        var pastes: Int? = 3
        var drawing = CompletableDeferred(Unit)

        override suspend fun edit(
            change: EditChange,
            keys: LongArray,
        ): Pair<Int, suspend () -> Unit>? {
            val what = "$change of ${keys.toList()}"
            done += what
            return if (changes) keys.size to suspend { done += "undo $what" } else null
        }

        override suspend fun copyColour(keys: LongArray): Boolean = hasColour.also { done += "copy ${keys.toList()}" }

        override suspend fun pasteColour(keys: LongArray): Pair<Int, suspend () -> Unit>? =
            pastes?.let { it to suspend { done += "undo paste into ${keys.toList()}" } }

        override suspend fun draw(key: Long) {
            drawing.await()
            done += "draw $key"
        }
    }

    private val store = Store()
    private val told = mutableListOf<EditMade>()

    private fun TestScope.edits() =
        PhotoEdits(store, backgroundScope, StandardTestDispatcher(testScheduler)).also { edits ->
            backgroundScope.launch { edits.made.collect { told += it } }
        }

    @Test
    fun `turning is told with how many it was, and can be undone`() =
        runTest {
            val edits = edits()
            edits.turn(-1, longArrayOf(1, 2))
            runCurrent()
            assertEquals(listOf(Edited.TURNED to 2), told.map { it.what to it.count })
            edits.undo(told.single())
            runCurrent()
            assertEquals(listOf("Turn(quarters=-1) of [1, 2]", "undo Turn(quarters=-1) of [1, 2]"), store.done)
        }

    @Test
    fun `what was done elsewhere is told and undone like the edits made here`() =
        runTest {
            val edits = edits()
            var isUndone = false
            edits.tell(EditMade(Edited.STYLED, 3) { isUndone = true })
            edits.tell(EditMade(Edited.UNCHANGED))
            runCurrent()
            assertEquals(listOf(Edited.STYLED to 3, Edited.UNCHANGED to 0), told.map { it.what to it.count })
            told.asReversed().forEach(edits::undo)
            runCurrent()
            assertTrue(isUndone)
        }

    @Test
    fun `copying light and colour is told, also when there are none`() =
        runTest {
            val edits = edits()
            edits.copyColour(longArrayOf(1))
            runCurrent()
            store.hasColour = false
            edits.copyColour(longArrayOf(2))
            runCurrent()
            assertEquals(listOf(Edited.COPIED, Edited.NO_COLOUR), told.map { it.what })
            assertEquals(listOf(null, null), told.map { it.undo })
            assertEquals(listOf("copy [1]", "copy [2]"), store.done)
        }

    @Test
    fun `pasting light and colour is told with how many it was, and can be undone`() =
        runTest {
            val edits = edits()
            edits.pasteColour(longArrayOf(1, 2, 3))
            runCurrent()
            edits.undo(told.single())
            store.pastes = 0
            edits.pasteColour(longArrayOf(4))
            runCurrent()
            assertEquals(listOf(Edited.STYLED to 3, Edited.UNCHANGED to 0), told.map { it.what to it.count })
            assertEquals("nothing to take back", null, told.last().undo)
            assertEquals(listOf("undo paste into [1, 2, 3]"), store.done)

            store.pastes = null
            edits.pasteColour(longArrayOf(5))
            runCurrent()
            assertEquals("why it failed is told elsewhere", 2, told.size)
        }

    @Test
    fun `what changed nothing is not told`() =
        runTest {
            store.changes = false
            val edits = edits()
            edits.reset(longArrayOf(1))
            edits.save(1, trail(turned))
            runCurrent()
            assertEquals(emptyList<EditMade>(), told)
            assertFalse("the editor closes all the same", edits.isSaving)
        }

    @Test
    fun `saving lasts until there is a picture, and is told then`() =
        runTest {
            store.drawing = CompletableDeferred()
            val edits = edits()
            edits.save(1, trail(turned))
            assertTrue(edits.isSaving)
            edits.save(1, trail(PhotoEdit.NONE))
            runCurrent()
            assertEquals(
                "a second tap is not another edit",
                listOf("${EditChange.Set(turned, "{}", steps = trail(turned).toSend())} of [1]"),
                store.done,
            )
            assertEquals(emptyList<EditMade>(), told)

            store.drawing.complete(Unit)
            runCurrent()
            assertFalse(edits.isSaving)
            assertEquals(listOf(Edited.SAVED), told.map { it.what })
        }

    @Test
    fun `saving a photo as its file is goes back to the original`() =
        runTest {
            val edits = edits()
            edits.save(1, trail(PhotoEdit.NONE))
            edits.reset(longArrayOf(2))
            runCurrent()
            assertEquals(listOf(Edited.RESET, Edited.RESET), told.map { it.what })
        }

    @Test
    fun `a photo whose light and colour stay is not the original again`() =
        runTest {
            edits().save(1, trail(PhotoEdit.NONE, brighter))
            runCurrent()
            assertEquals(listOf(Edited.SAVED), told.map { it.what })
        }
}
