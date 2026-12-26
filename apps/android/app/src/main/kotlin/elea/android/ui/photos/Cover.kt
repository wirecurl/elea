package elea.android.ui.photos

import android.content.Context
import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.RetainObserver
import androidx.compose.runtime.retain.retain
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import elea.android.R
import elea.android.ui.components.EleaIcon
import elea.store.Cover
import elea.store.Library
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel

/** Loads the images of [covers] at least [pixels] wide and high, the first ones first. */
internal fun ImageLoader<Bitmap>.wantCovers(
    covers: List<Cover>,
    pixels: Int,
) = want(
    Wanted(LongArray(covers.size) { covers[it].key }, IntArray(covers.size) { covers[it].version }, pixels),
    fetch = true,
)

/** A cover as far as it has come: the image, else its blurred placeholder. */
@Composable
internal fun CoverImage(
    cover: Cover,
    images: ImageLoader<Bitmap>,
    modifier: Modifier = Modifier,
) {
    val blurred = remember(cover) { cover.thumbhash?.let(::placeholder)?.asImageBitmap() }
    val image = images.arrivals.let { _ -> images[cover.key] }
    val shown = remember(image, blurred) { image?.asImageBitmap() ?: blurred }
    Box(modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest)) {
        if (shown != null) Image(shown, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

/** What stands for photos that are together: their [cover], or an icon without one, their [name] and what is [about] it. */
@Composable
internal fun CoverTile(
    cover: Cover?,
    images: ImageLoader<Bitmap>,
    name: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int = R.drawable.lucide_images,
    about: @Composable ColumnScope.() -> Unit,
) = PictureTile(
    name,
    { square -> if (cover == null) NoCover(icon, square) else CoverImage(cover, images, square) },
    modifier,
    about,
)

/** A square [picture] with a [name] and what is [about] it. */
@Composable
internal fun PictureTile(
    name: String,
    picture: @Composable (Modifier) -> Unit,
    modifier: Modifier = Modifier,
    about: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier) {
        picture(Modifier.fillMaxWidth().aspectRatio(1f).clip(MaterialTheme.shapes.large))
        Text(
            name,
            Modifier.padding(start = 4.dp, top = 8.dp, end = 4.dp),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.titleMedium,
        )
        Column(Modifier.padding(start = 4.dp, end = 4.dp, bottom = 4.dp), content = about)
    }
}

/** A line below the name of a [CoverTile]. */
@Composable
internal fun AboutCover(text: String) =
    Text(
        text,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )

@Composable
private fun NoCover(
    @DrawableRes icon: Int,
    modifier: Modifier,
) {
    Box(modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest), Alignment.Center) {
        EleaIcon(icon, null, size = 32.dp, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** Images for covers that outlast a rotation. */
private class Covers(
    context: Context,
    library: Library,
) : RetainObserver {
    private val work = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val images = thumbnails(context, library, work, most = 64L shl 20)

    override fun onRetained() = Unit

    override fun onEnteredComposition() = Unit

    override fun onExitedComposition() = Unit

    override fun onRetired() = work.cancel()

    override fun onUnused() = work.cancel()
}

@Composable
internal fun rememberCovers(library: Library): ImageLoader<Bitmap> {
    val context = LocalContext.current.applicationContext
    return retain(library) { Covers(context, library) }.images
}
