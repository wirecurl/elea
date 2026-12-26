package elea.android.ui.photos.edit

import android.graphics.Bitmap
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.ColorSpace
import android.graphics.Paint
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withClip
import elea.engine.BrightnessMap
import elea.engine.DetailMap
import elea.engine.Development
import elea.engine.Grain
import elea.engine.LightMap
import elea.engine.PhotoMap
import elea.engine.Rows
import elea.engine.Space
import elea.engine.Vignette
import java.nio.ByteBuffer
import kotlin.math.min

/** Rows drawn at a time. All pixels of a photo as an array would take much of the little memory an app gets for those. */
internal const val STRIP = 256

internal val SRGB: ColorSpace = ColorSpace.get(ColorSpace.Named.SRGB)
private val DISPLAY_P3 = ColorSpace.get(ColorSpace.Named.DISPLAY_P3)

/** What the numbers of this space mean. Both are made of red, green and blue. */
internal val Space.rgb: ColorSpace.Rgb
    get() = (if (this == Space.DISPLAY_P3) DISPLAY_P3 else SRGB) as ColorSpace.Rgb

/** The space in which light and colour are drawn, which for a wide one is Display P3 as on the server. */
internal fun ColorSpace?.toDraw(): ColorSpace = if (this?.isWideGamut == true) DISPLAY_P3 else SRGB

/** Of a picture decoded into the space that [toDraw] says. */
internal val Bitmap.space: Space get() = if (colorSpace == DISPLAY_P3) Space.DISPLAY_P3 else Space.SRGB

internal val copying = Paint().apply { blendMode = BlendMode.SRC }

/** Calls [work] with the pixels of a strip after the other, in one array for all of them. */
private inline fun Bitmap.strips(work: (Bitmap, ByteArray, Rows) -> Unit) {
    val strip = createBitmap(width, min(STRIP, height), colorSpace = colorSpace ?: SRGB)
    val pixels = ByteArray(strip.byteCount)
    val canvas = Canvas(strip)
    for (first in 0 until height step STRIP) {
        canvas.drawBitmap(this, 0f, -first.toFloat(), copying)
        strip.copyPixelsToBuffer(ByteBuffer.wrap(pixels))
        work(strip, pixels, Rows(first, min(STRIP, height - first), width, height))
    }
    strip.recycle()
}

/** How bright it is where in this photo, which is in the memory of the app. */
internal fun Bitmap.lightMap(): LightMap = LightMap(width, height, space).also(::tell)

/** The detail of this photo, which is in the memory of the app. */
internal fun Bitmap.detailMap(): DetailMap = DetailMap(width, height, space).also(::tell)

/** How bright it is around each place of this photo, which is in the memory of the app. */
internal fun Bitmap.brightnessMap(): BrightnessMap = BrightnessMap(width, height, space).also(::tell)

private fun Bitmap.tell(map: PhotoMap) = strips { _, pixels, rows -> map.add(pixels, rows) }

/** Gives this photo, which can be changed and is in the memory of the app, other light and colour. */
internal fun Bitmap.develop(development: Development) = redraw(development::draw)

/**
 * Gives this picture, which is what the crop has left of a photo and can be changed, what comes last in [adjustments]:
 * their vignette, and their grain over that.
 */
internal fun Bitmap.finish(adjustments: String) {
    Vignette.of(adjustments, width, height)?.use { redraw(it::draw) }
    Grain.of(adjustments, width, height)?.use { redraw { pixels, rows -> it.draw(pixels, rows) } }
}

private fun Bitmap.redraw(draw: (ByteArray, Rows) -> Unit) {
    val canvas = Canvas(this)
    strips { strip, pixels, rows ->
        draw(pixels, rows)
        strip.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
        canvas.withClip(0, rows.first, width, rows.first + rows.count) {
            drawBitmap(strip, 0f, rows.first.toFloat(), copying)
        }
    }
}
