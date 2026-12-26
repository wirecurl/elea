package elea.android.ui.photos.edit

import android.content.res.Resources
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.retain.RetainObserver
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import elea.android.R
import elea.android.ui.photos.Labels
import elea.core.ApiException
import elea.store.EditChange
import elea.store.Library
import elea.store.Rendition
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What was done to how photos look. */
internal enum class Edited {
    SAVED,
    TURNED,
    RESET,

    /** They got a look, or the light and colour of another photo. */
    STYLED,

    /** They have it already. */
    UNCHANGED,

    /** The light and colour of one were copied, or it has none of its own. */
    COPIED,
    NO_COLOUR,

    /** There are no photos to edit, or only a newer app can edit them. */
    NO_PHOTOS,
    LATER,
}

/** An edit of [count] photos, and what takes it back, if anything was done. */
internal class EditMade(
    val what: Edited,
    val count: Int = 0,
    val undo: (suspend () -> Unit)? = null,
)

/** What of the library edits need. */
internal interface EditStore {
    /** How many photos it changed, and what takes that back; null when it changed nothing. */
    suspend fun edit(
        change: EditChange,
        keys: LongArray,
    ): Pair<Int, suspend () -> Unit>?

    /** Copies the light and colour of the photo among these [keys]; false when it has none of its own. */
    suspend fun copyColour(keys: LongArray): Boolean

    /** Gives photos what was copied, as [edit] does; it changed none when their number is 0. Null when it failed. */
    suspend fun pasteColour(keys: LongArray): Pair<Int, suspend () -> Unit>?

    /** Draws what the photo with this [key] shows now, as far as that takes nothing from the server. */
    suspend fun draw(key: Long)
}

private class LibraryEdits(
    private val library: Library,
) : EditStore {
    override suspend fun edit(
        change: EditChange,
        keys: LongArray,
    ): Pair<Int, suspend () -> Unit>? =
        library.edit(change, keys)?.let { undo -> undo.count to suspend { library.undo(undo) } }

    override suspend fun copyColour(keys: LongArray): Boolean = library.copyColour(keys)

    override suspend fun pasteColour(keys: LongArray): Pair<Int, suspend () -> Unit>? =
        library.pasteColour(keys)?.let { done ->
            (done.undo?.count ?: 0) to suspend { done.undo?.let { library.undo(it) } }
        }

    override suspend fun draw(key: Long) {
        try {
            listOf(Rendition.THUMBNAIL, Rendition.PREVIEW).forEach { library.image(key, it, fetch = false) }
        } catch (_: ApiException) {
            // Whoever shows it asks again.
        }
    }
}

/** What a page changes about how photos look. It outlasts a rotation. */
@Stable
internal class PhotoEdits(
    private val store: EditStore,
    private val work: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main),
    private val desk: CoroutineDispatcher = Dispatchers.Default,
) : RetainObserver {
    /** Whether an edit is being saved. */
    var isSaving by mutableStateOf(false)
        private set

    private val told = Channel<EditMade>(Channel.UNLIMITED)
    val made = told.receiveAsFlow()

    /** Has what was done elsewhere told with the edits made here. */
    fun tell(made: EditMade) {
        told.trySend(made)
    }

    fun turn(
        quarters: Int,
        keys: LongArray,
    ) {
        work.launch { change(Edited.TURNED, EditChange.Turn(quarters), keys)?.let(told::trySend) }
    }

    fun reset(keys: LongArray) {
        work.launch { change(Edited.RESET, EditChange.Reset, keys)?.let(told::trySend) }
    }

    fun copyColour(keys: LongArray) {
        work.launch { tell(EditMade(if (store.copyColour(keys)) Edited.COPIED else Edited.NO_COLOUR)) }
    }

    fun pasteColour(keys: LongArray) {
        work.launch {
            val (count, undo) = store.pasteColour(keys) ?: return@launch
            tell(if (count == 0) EditMade(Edited.UNCHANGED) else EditMade(Edited.STYLED, count, undo))
        }
    }

    /** Has the photo with this [key] look as the [trail] shows it. That lasts until there is a picture of it. */
    fun save(
        key: Long,
        trail: Trail,
    ) {
        if (isSaving) return
        isSaving = true
        work.launch {
            try {
                val (draft, colour, masks) = trail.shown
                val steps = withContext(desk) { trail.toSend() }
                val what = if (trail.shown.isOriginal) Edited.RESET else Edited.SAVED
                val made = change(what, EditChange.Set(draft.edit, colour.text, masks, steps), longArrayOf(key))
                store.draw(key)
                made?.let(told::trySend)
            } finally {
                isSaving = false
            }
        }
    }

    private suspend fun change(
        what: Edited,
        change: EditChange,
        keys: LongArray,
    ): EditMade? = store.edit(change, keys)?.let { (count, undo) -> EditMade(what, count, undo) }

    fun undo(made: EditMade) {
        work.launch { made.undo?.invoke() }
    }

    override fun onRetained() = Unit

    override fun onEnteredComposition() = Unit

    override fun onExitedComposition() = Unit

    override fun onRetired() = work.cancel()

    override fun onUnused() = work.cancel()
}

@Composable
internal fun rememberPhotoEdits(library: Library): PhotoEdits = retain(library) { PhotoEdits(LibraryEdits(library)) }

private fun EditMade.text(
    resources: Resources,
    labels: Labels,
): String =
    when (what) {
        Edited.SAVED -> resources.getString(R.string.edit_saved)
        Edited.TURNED -> labels.count(R.plurals.edit_turned, count)
        Edited.RESET -> resources.getString(R.string.edit_reset_done)
        Edited.STYLED -> labels.count(R.plurals.look_applied, count)
        Edited.UNCHANGED -> resources.getString(R.string.look_unchanged)
        Edited.COPIED -> resources.getString(R.string.colour_copied)
        Edited.NO_COLOUR -> resources.getString(R.string.colour_copy_none)
        Edited.NO_PHOTOS -> resources.getString(R.string.look_only_photos)
        Edited.LATER -> resources.getString(R.string.refused_edit_unknown)
    }

/** Tells in [messages] what the [edits] did, and takes one back if the user wants that; [onStyled] after [Edited.STYLED]. */
@Composable
internal fun EditOutcomes(
    edits: PhotoEdits,
    messages: SnackbarHostState,
    labels: Labels,
    onStyled: () -> Unit,
) {
    val resources = LocalResources.current
    val styled by rememberUpdatedState(onStyled)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(edits, messages, resources, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            // The next one takes the place of the one before.
            edits.made.collectLatest {
                if (it.what == Edited.STYLED) styled()
                val undo = it.undo?.let { resources.getString(R.string.undo) }
                val answer = messages.showSnackbar(it.text(resources, labels), undo, duration = SnackbarDuration.Long)
                if (answer == SnackbarResult.ActionPerformed) edits.undo(it)
            }
        }
    }
}
