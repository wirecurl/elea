package elea.android.ui.photos

import android.content.res.Resources
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import elea.android.R
import elea.store.Library
import elea.store.RefusedChange
import kotlinx.coroutines.flow.Flow

/** Where a page shows short messages, and with them when the server refused a change, which was undone. */
@Composable
internal fun Messages(
    library: Library,
    host: SnackbarHostState,
    modifier: Modifier = Modifier,
) {
    val labels = rememberLabels()
    val resources = LocalResources.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(library, resources, lifecycle) {
        library.refused.showEach(lifecycle) {
            // It may be the very change the one before says was made. That of the other photos can still be undone there.
            if (it.leftOut == null) host.currentSnackbarData?.dismiss()
            host.showSnackbar(it.text(resources, labels))
        }
    }
    SnackbarHost(host, modifier)
}

/** Shows one after the other while the user can see it; one that is cut short comes again when they are back. */
internal suspend fun <T : Any> Flow<T>.showEach(
    lifecycle: Lifecycle,
    show: suspend (T) -> Unit,
) {
    var open: T? = null
    lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
        open?.let { show(it) }
        open = null
        collect {
            open = it
            show(it)
            open = null
        }
    }
}

private fun RefusedChange.text(
    resources: Resources,
    labels: Labels,
): String {
    leftOut?.let { (album, count) ->
        val isTrashed = code == "asset_trashed"
        return if (album == null) {
            val text =
                when {
                    isTrashed -> R.plurals.left_out_trashed
                    code == "photos_not_ready" -> R.plurals.left_out_not_ready
                    else -> R.plurals.left_out_gone
                }
            resources.getQuantityString(text, count, labels.number(count))
        } else {
            val text = if (isTrashed) R.plurals.album_left_out_trashed else R.plurals.album_left_out_gone
            resources.getQuantityString(text, count, labels.number(count), album)
        }
    }
    return resources.getString(
        when (code) {
            null -> R.string.refused_storage
            "asset_trashed" -> R.string.refused_trashed
            "assets_not_found", "asset_not_found" -> R.string.refused_gone
            "album_not_found" -> R.string.refused_album_gone
            "album_forbidden" -> R.string.refused_album_forbidden
            "album_entry_forbidden" -> R.string.refused_album_entry
            "asset_not_in_album" -> R.string.refused_album_cover
            "smart_album" -> R.string.refused_album_smart
            "asset_not_stacked" -> R.string.refused_not_stacked
            "no_raw" -> R.string.refused_no_raw
            "move_forbidden" -> R.string.refused_move
            "person_not_found" -> R.string.refused_person_gone
            "place_not_found" -> R.string.refused_place_gone
            "too_many_pins" -> R.string.refused_too_many_pins
            "face_not_found", "faces_not_found" -> R.string.refused_face_gone
            "picture_changed" -> if (isEdit) R.string.refused_edit_elsewhere else R.string.refused_picture_changed
            "place_taken" -> R.string.refused_place_taken
            "too_many_faces" -> R.string.refused_too_many_faces
            "face_not_drawn" -> R.string.refused_face_not_drawn
            "invalid_face_place" -> R.string.refused_face_place
            "another_library" -> R.string.refused_other_library
            "no_capture_time" -> R.string.refused_no_capture_time
            "invalid_capture_time" -> R.string.refused_capture_time
            "correction_not_found" -> R.string.refused_correction_undo
            "invalid_edit" -> R.string.refused_edit
            "not_a_photo" -> R.string.refused_edit_video
            "photo_edit_not_found" -> R.string.refused_edit_undo
            "unknown_edit" -> R.string.refused_edit_unknown
            "photos_not_ready" -> R.string.refused_not_ready
            "edit_not_found" -> R.string.refused_undo
            "shared_library_not_found", "not_a_member" -> R.string.refused_no_shared_library
            else -> R.string.refused_other
        },
    )
}
