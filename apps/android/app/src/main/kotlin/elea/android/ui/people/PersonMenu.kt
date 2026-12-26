package elea.android.ui.people

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import elea.android.R
import elea.android.ui.collections.PinMenuItem
import elea.android.ui.components.EleaIcon
import elea.store.PersonChange
import elea.store.PersonSummary
import elea.store.Pin

/**
 * What can be done with a person as a whole; without being [online], what the server decides says so. It can be opened
 * with [onOpen] where it is not.
 */
@Composable
internal fun PersonMenu(
    open: Boolean,
    summary: PersonSummary,
    edits: PeopleEdits,
    online: Boolean,
    onDismiss: () -> Unit,
    onOpen: (() -> Unit)? = null,
) {
    val resources = LocalResources.current
    val (person, _, face) = summary
    DropdownMenu(open, onDismiss) {
        val choose = { action: () -> Unit ->
            onDismiss()
            action()
        }
        if (onOpen != null) {
            PersonMenuItem(R.drawable.lucide_maximize, stringResource(R.string.tile_open)) { choose(onOpen) }
            HorizontalDivider()
        }
        PinMenuItem(Pin.OfPerson(person.id), choose)
        PersonMenuItem(
            R.drawable.lucide_pencil,
            stringResource(if (person.name == null) R.string.person_add_name else R.string.person_rename),
        ) { choose { edits.ask(PersonQuestion.Name(person, face)) } }
        PersonMenuItem(
            R.drawable.lucide_merge,
            stringResource(R.string.person_merge),
            obstacle = if (online) null else stringResource(R.string.people_needs_server),
        ) { choose { edits.ask(PersonQuestion.Merge(person, face)) } }
        if (face != null) {
            PersonMenuItem(R.drawable.lucide_image, stringResource(R.string.person_cover)) {
                choose { edits.ask(PersonQuestion.Cover(person, face)) }
            }
        }
        if (person.name != null) {
            PersonMenuItem(R.drawable.lucide_user_x, stringResource(R.string.person_remove_name)) {
                val done = resources.getString(R.string.person_name_removed)
                choose { edits.change(PersonChange.Rename(person.id, name = null), done) }
            }
        }
        PersonMenuItem(
            if (person.isHidden) R.drawable.lucide_eye else R.drawable.lucide_eye_off,
            stringResource(if (person.isHidden) R.string.person_show else R.string.person_hide),
        ) {
            val done = resources.getString(if (person.isHidden) R.string.person_shown else R.string.person_hidden)
            choose { edits.change(PersonChange.Hide(person.id, !person.isHidden), done) }
        }
    }
}

/** An item of a menu about people; one with an [obstacle] is off and says why. */
@Composable
internal fun PersonMenuItem(
    @DrawableRes icon: Int,
    label: String,
    obstacle: String? = null,
    onClick: () -> Unit,
) = DropdownMenuItem(
    text = {
        Column(Modifier.padding(vertical = 8.dp)) {
            Text(label)
            if (obstacle != null) {
                // Readable, unlike the rest of an item that is off.
                Text(
                    obstacle,
                    Modifier.widthIn(max = 260.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    },
    enabled = obstacle == null,
    leadingIcon = { EleaIcon(icon, null, size = 20.dp) },
    onClick = onClick,
)
