package elea.android.ui.collections

import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import elea.android.R
import elea.android.ui.AlbumRoute
import elea.android.ui.CollectionRoute
import elea.android.ui.FavouritesRoute
import elea.android.ui.Nav
import elea.android.ui.PlacesRoute
import elea.android.ui.albums.MenuItem
import elea.android.ui.people.FaceImage
import elea.android.ui.people.count
import elea.android.ui.people.label
import elea.android.ui.photos.AboutCover
import elea.android.ui.photos.CoverTile
import elea.android.ui.photos.ImageLoader
import elea.android.ui.photos.Labels
import elea.android.ui.photos.PictureTile
import elea.android.ui.places.route
import elea.store.CollectionSummary
import elea.store.Cover
import elea.store.PhotoCollection
import elea.store.PinChange
import elea.store.Pinned

/** Tells its tile from the others, also after Android has closed the app. */
internal val Pinned.key: String get() = "pin $pin"

/** The photo that stands for it; the [collections] are those that hold something. */
internal fun Pinned.cover(collections: Map<PhotoCollection, CollectionSummary>): Cover? =
    when (this) {
        is Pinned.OfCollection -> collections[collection]?.cover
        is Pinned.OfAlbum -> album.cover
        is Pinned.OfPlace -> summary.cover
        is Pinned.OfPerson, is Pinned.Favourites, is Pinned.Places -> null
    }

/**
 * A tile that opens with a tap. Where it [hasMenu], holding it opens a [menu], whose items get what closes it and does
 * something.
 */
@Composable
internal fun HeldTile(
    name: String,
    hasMenu: Boolean,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
    menu: @Composable ColumnScope.(choose: (() -> Unit) -> Unit) -> Unit,
    tile: @Composable (Modifier) -> Unit,
) {
    var asks by remember { mutableStateOf(false) }
    Box(modifier) {
        tile(
            Modifier.clip(MaterialTheme.shapes.large).combinedClickable(
                onLongClickLabel = stringResource(R.string.tile_actions, name).takeIf { hasMenu },
                onLongClick = { asks = true }.takeIf { hasMenu },
                onClick = onOpen,
            ),
        )
        DropdownMenu(asks, { asks = false }) {
            menu { action ->
                asks = false
                action()
            }
        }
    }
}

/** Something [pinned], which goes [ahead] of the one before it or [back] behind the next one unless it cannot. */
@Composable
internal fun PinnedTile(
    pinned: Pinned,
    collections: Map<PhotoCollection, CollectionSummary>,
    ahead: PinChange.Move?,
    back: PinChange.Move?,
    covers: ImageLoader<Bitmap>,
    labels: Labels,
    nav: Nav,
    modifier: Modifier = Modifier,
) {
    val pins = LocalPins.current
    val name =
        when (pinned) {
            is Pinned.Favourites -> stringResource(R.string.favourites)
            is Pinned.Places -> stringResource(R.string.places)
            is Pinned.OfCollection -> stringResource(pinned.collection.label)
            is Pinned.OfAlbum -> pinned.album.name
            is Pinned.OfPerson -> pinned.summary.person.label()
            is Pinned.OfPlace -> labels.city(pinned.summary.place)
        }
    val open = {
        when (pinned) {
            is Pinned.Favourites -> nav.open(FavouritesRoute)
            is Pinned.Places -> nav.open(PlacesRoute)
            is Pinned.OfCollection -> nav.open(CollectionRoute(pinned.collection.key))
            is Pinned.OfAlbum -> nav.open(AlbumRoute(pinned.album.id))
            is Pinned.OfPerson -> nav.openPerson(pinned.summary.person.id)
            is Pinned.OfPlace -> nav.open(pinned.summary.route)
        }
    }
    HeldTile(
        name,
        hasMenu = true,
        open,
        modifier,
        menu = { choose ->
            ahead?.let { MenuItem(R.drawable.lucide_arrow_left, R.string.pin_forward) { choose { pins.change(it) } } }
            back?.let { MenuItem(R.drawable.lucide_arrow_right, R.string.pin_back) { choose { pins.change(it) } } }
            if (ahead != null || back != null) HorizontalDivider()
            PinMenuItem(pinned.pin, choose)
        },
    ) { tile ->
        val about =
            when (pinned) {
                is Pinned.Favourites -> {
                    labels.count(R.plurals.timeline_count, pinned.count)
                }

                is Pinned.Places -> {
                    labels.count(R.plurals.pinned_places, pinned.count)
                }

                is Pinned.OfCollection -> {
                    labels
                        .count(R.plurals.timeline_count, collections[pinned.collection]?.count ?: 0)
                }

                is Pinned.OfAlbum -> {
                    labels.count(R.plurals.timeline_count, pinned.album.count)
                }

                is Pinned.OfPerson -> {
                    pinned.summary.count(labels)
                }

                is Pinned.OfPlace -> {
                    labels.count(R.plurals.timeline_count, pinned.summary.count)
                }
            }
        if (pinned is Pinned.OfPerson) {
            PictureTile(name, { FaceImage(pinned.summary.face, it) }, tile) { AboutCover(about) }
        } else {
            CoverTile(pinned.cover(collections), covers, name, tile, pinned.icon) { AboutCover(about) }
        }
    }
}

/** What stands for it without a photo. */
@get:DrawableRes
private val Pinned.icon: Int
    get() =
        when (this) {
            is Pinned.Favourites -> R.drawable.lucide_heart
            is Pinned.Places, is Pinned.OfPlace -> R.drawable.lucide_map_pin
            is Pinned.OfCollection -> R.drawable.lucide_gallery_vertical_end
            is Pinned.OfAlbum -> R.drawable.lucide_square_library
            is Pinned.OfPerson -> R.drawable.lucide_user
        }
