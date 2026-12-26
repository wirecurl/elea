package elea.android.ui.photos.edit

import android.graphics.Bitmap
import androidx.compose.runtime.Immutable
import androidx.compose.ui.geometry.Offset
import androidx.core.graphics.createBitmap
import elea.core.BrushStroke
import elea.core.Mask
import elea.core.Place
import elea.engine.BrightnessMap
import elea.engine.Brush
import elea.engine.MaskPlaces
import java.nio.ByteBuffer

/** A stroke of the [brush] while a finger draws it along a [path], and that finger. */
@Immutable
internal data class OpenStroke(
    val brush: Brush,
    val radius: Double,
    val path: List<Place>,
    val finger: Finger,
) {
    /** Where on the screen it is, and how wide it paints there. */
    data class Finger(
        val at: Offset,
        val radius: Float,
    )

    /** In no more than so many points; null when there is room for none. */
    fun within(room: Int): BrushStroke? = brush.strokeAlong(path, radius, room)
}

/** Where a [mask] is with the [stroke] that is being drawn in it, which gets no more points than there is [room] for. */
internal data class MaskArea(
    val mask: Mask,
    val stroke: OpenStroke?,
    val room: Int,
)

/** What is worked out of a [photo] for its masks, once it is asked for. */
internal class MaskGround(
    photo: Bitmap,
) : AutoCloseable {
    private val map = lazy { photo.brightnessMap() }
    private val coverages = lazy { MaskPlaces(photo.width, photo.height) }
    val brightness: BrightnessMap get() = map.value
    val places: MaskPlaces get() = coverages.value

    /** How much of a mask is where, for laying a colour over the photo. */
    fun draw(area: MaskArea): Bitmap {
        val (mask, stroke, room) = area
        val cells = places.area(mask, stroke?.within(room), if (mask.brightness == null) null else brightness)
        return createBitmap(cells.width, cells.height, Bitmap.Config.ALPHA_8).also {
            it.copyPixelsFromBuffer(ByteBuffer.wrap(cells.bytes))
        }
    }

    override fun close() = listOf(map, coverages).filter { it.isInitialized() }.forEach { it.value.close() }
}
