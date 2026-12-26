package elea.android.ui.albums

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import elea.android.R
import elea.android.ui.AlbumLinksRoute
import elea.android.ui.AlbumMembersRoute
import elea.android.ui.CriteriaRoute
import elea.android.ui.Nav
import elea.android.ui.collections.PinMenuItem
import elea.android.ui.components.EleaIcon
import elea.android.ui.components.NameDialog
import elea.android.ui.household.Dealings
import elea.android.ui.household.ServerDialog
import elea.store.Album
import elea.store.AlbumChange
import elea.store.AlbumRole
import elea.store.Library
import elea.store.Pin

/** What a user is asked before it happens to an album. */
internal enum class AlbumQuestion { RENAME, DELETE, LEAVE }

/**
 * What can be done with an [album] as a whole, which is little with one of somebody else. [onOpen] where it is not open:
 * the page of one that is has its links beside the menu.
 */
@Composable
internal fun AlbumMenu(
    album: Album,
    open: Boolean,
    onDismiss: () -> Unit,
    nav: Nav,
    onOpen: (() -> Unit)? = null,
    onAsk: (AlbumQuestion) -> Unit,
) {
    DropdownMenu(open, onDismiss) {
        val choose = { action: () -> Unit ->
            onDismiss()
            action()
        }
        if (onOpen != null) {
            MenuItem(R.drawable.lucide_maximize, R.string.tile_open) { choose(onOpen) }
            HorizontalDivider()
        }
        PinMenuItem(Pin.OfAlbum(album.id), choose, below = true)
        val members = { choose { nav.open(AlbumMembersRoute(album.id)) } }
        if (album.role == AlbumRole.OWNER) {
            MenuItem(R.drawable.lucide_pencil, R.string.album_rename) { choose { onAsk(AlbumQuestion.RENAME) } }
            if (album.isSmart) {
                MenuItem(R.drawable.lucide_sliders_horizontal, R.string.smart_edit) {
                    choose { nav.open(CriteriaRoute(album.id)) }
                }
            }
            HorizontalDivider()
            MenuItem(R.drawable.lucide_users, R.string.album_members, members)
            if (onOpen != null) {
                MenuItem(R.drawable.lucide_link, R.string.album_share) {
                    choose { nav.open(AlbumLinksRoute(album.id)) }
                }
            }
            HorizontalDivider()
            MenuItem(R.drawable.lucide_trash, R.string.album_delete) { choose { onAsk(AlbumQuestion.DELETE) } }
        } else {
            MenuItem(R.drawable.lucide_users, R.string.album_members_show, members)
            HorizontalDivider()
            MenuItem(R.drawable.lucide_log_out, R.string.album_leave) { choose { onAsk(AlbumQuestion.LEAVE) } }
        }
    }
}

@Composable
internal fun MenuItem(
    @DrawableRes icon: Int,
    @StringRes label: Int,
    onClick: () -> Unit,
) {
    DropdownMenuItem(
        text = { Text(stringResource(label)) },
        leadingIcon = { EleaIcon(icon, null, size = 20.dp) },
        onClick = onClick,
    )
}

/**
 * Asks the [question] about the [album]; [onChange] gets the answer. Leaving it is up to the server at once, and
 * [onLeft] tells that it is done.
 */
@Composable
internal fun AlbumDialog(
    question: AlbumQuestion,
    album: Album,
    library: Library,
    onChange: (AlbumChange) -> Unit,
    onLeft: () -> Unit,
    onDismiss: () -> Unit,
) {
    when (question) {
        AlbumQuestion.RENAME -> {
            NameDialog(
                stringResource(R.string.album_rename_title),
                stringResource(R.string.album_rename),
                onConfirm = { onChange(AlbumChange.Rename(album.id, it)) },
                onDismiss,
                initial = album.name,
            )
        }

        AlbumQuestion.DELETE -> {
            AlertDialog(
                onDismissRequest = onDismiss,
                title = { Text(stringResource(R.string.album_delete_title, album.name)) },
                text = {
                    val shared = R.string.album_delete_shared.takeIf { album.members > 0 }
                    Text(listOfNotNull(R.string.album_delete_text, shared).map { stringResource(it) }.joinToString(" "))
                },
                confirmButton = {
                    TextButton({ onChange(AlbumChange.Delete(album.id)) }) {
                        Text(stringResource(R.string.album_delete))
                    }
                },
                dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
            )
        }

        AlbumQuestion.LEAVE -> {
            LeaveAlbumDialog(album, library, onLeft, onDismiss)
        }
    }
}

/** Stays until the server has taken the user out of the [album], and says why it did not. */
@Composable
private fun LeaveAlbumDialog(
    album: Album,
    library: Library,
    onLeft: () -> Unit,
    onDismiss: () -> Unit,
) {
    val dealings = viewModel(key = "leave ${album.id}") { Dealings<AlbumQuestion>() }
    var asked by remember(dealings) { mutableStateOf(false) }
    var left by remember(dealings) { mutableStateOf(false) }
    LaunchedEffect(dealings) {
        dealings.ask(AlbumQuestion.LEAVE)
        asked = true
    }
    if (asked && dealings.question == null) return LaunchedEffect(Unit) { if (left) onLeft() else onDismiss() }
    ServerDialog(
        stringResource(R.string.album_leave_title, album.name),
        stringResource(R.string.album_leave),
        dealings,
        onConfirm = {
            dealings.send {
                library.albumMembers.leave(album.id)
                left = true
            }
        },
    ) {
        Text(stringResource(R.string.album_leave_text))
    }
}

/** Asks whether to share a smart album all the same, although it goes on to show what nobody has looked at. */
@Composable
internal fun FuturePhotosDialog(
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.smart_confirm_title)) },
        text = { Text(text) },
        confirmButton = { TextButton(onConfirm) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
