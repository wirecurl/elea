package elea.android.ui.photos.edit

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
import android.util.Size
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import elea.android.ui.photos.PhoneImages
import elea.android.ui.photos.decoding
import elea.android.ui.photos.unlessUnreadable
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.core.Projection
import elea.engine.Colour
import elea.engine.Development
import elea.engine.LookTable
import elea.engine.MaskPlaces
import elea.engine.PhotoMasks
import elea.store.EditLight
import elea.store.EditPainter
import elea.store.PhoneFile
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

private const val QUALITY = 90

/** The most pixels to decode, 50 MB, however little is cut out of them: four photos are drawn at once. */
private const val PIXELS = 12_600_000

/** Draws edits with Android's own means, from pictures that need not be larger than what comes of them. */
internal class BitmapPainter(
    context: Context,
) : EditPainter {
    private val resolver = context.contentResolver

    override fun knows(colour: String): Boolean = Development.knows(Colour.of(colour).adjustments)

    override suspend fun draw(
        file: File,
        edit: PhotoEdit,
        light: EditLight?,
        side: Int,
    ) = draw(ImageDecoder.createSource(file), edit, light, side)

    override suspend fun draw(
        file: PhoneFile,
        edit: PhotoEdit,
        light: EditLight?,
        side: Int,
    ) = draw(PhoneImages.sourceOf(resolver, file), edit, light, side)

    private suspend fun draw(
        source: ImageDecoder.Source,
        edit: PhotoEdit,
        light: EditLight?,
        side: Int,
    ): ByteArray? =
        withContext(decoding) {
            unlessUnreadable { decode(source, edit, side, isLit = light != null) }?.let { decoded ->
                (if (light == null) decoded else lit(decoded, light))?.let { photo ->
                    val jpeg = ByteArrayOutputStream()
                    val picture = paint(photo, edit, side)
                    if (light != null) picture.finish(light.adjustments)
                    picture.compress(Bitmap.CompressFormat.JPEG, QUALITY, jpeg)
                    jpeg.toByteArray()
                }
            }
        }

    /** The whole photo, as small as leaves the picture its [side]. */
    private fun decode(
        source: ImageDecoder.Source,
        edit: PhotoEdit,
        side: Int,
        isLit: Boolean,
    ): Bitmap =
        ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val size = PhotoSize(info.size.width, info.size.height)
            val picture = edit.sizeOf(size)
            val sample = (max(picture.width, picture.height) / (side * edit.mostEnlarged(size))).toInt()
            decoder.setTargetSampleSize(max(sample, sampleWithin(PIXELS, info.size)))
            if (isLit) {
                decoder.setTargetColorSpace(info.colorSpace.toDraw())
                decoder.isMutableRequired = true
            }
            // A canvas of the phone's memory cannot draw what lies in that of the graphics chip.
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }

    /**
     * The whole photo, which what depends on a place goes by, in the light and colour of an edit; null when they cannot
     * be drawn. A vignette and grain come later.
     */
    private fun lit(
        decoded: Bitmap,
        light: EditLight,
    ): Bitmap? {
        val isPlain = decoded.config == Bitmap.Config.ARGB_8888
        val photo = if (isPlain) decoded else decoded.copy(Bitmap.Config.ARGB_8888, true)
        val adjustments = light.adjustments
        val recipe = Recipe(masks = light.masks.filterNot { it.isNeutral })
        val open = ArrayList<AutoCloseable>()

        fun <T : AutoCloseable> T.closedLater() = also(open::add)
        return try {
            val look = LookTable.neededBy(adjustments)?.let { sha256 -> light.table?.let { LookTable.of(sha256, it) } }
            look?.closedLater()
            val even = if (Development.needsLight(adjustments)) photo.lightMap().closedLater() else null
            val needsDetail = Development.needsDetail(adjustments) || recipe.changesDetail
            val detail = if (needsDetail) photo.detailMap().closedLater() else null
            val brightness = if (recipe.hasRanges) photo.brightnessMap().closedLater() else null
            val masks =
                recipe.masks.ifEmpty { null }?.let {
                    PhotoMasks(it, MaskPlaces(photo.width, photo.height).closedLater(), brightness)
                }
            Development
                .of(adjustments, photo.space, even, detail, look, masks = masks)
                ?.use(photo::develop)
                ?.let { photo }
        } finally {
            open.forEach { it.close() }
        }
    }

    private fun paint(
        photo: Bitmap,
        edit: PhotoEdit,
        side: Int,
    ): Bitmap {
        val size = PhotoSize(photo.width, photo.height)
        val crop = edit.cropOf(size.turned(edit.quarterTurns))
        val scale = min(side / max(crop.width, crop.height).toFloat(), 1f)
        val (width, height) = listOf(crop.width, crop.height).map { max((it * scale).roundToInt(), 1) }
        val space = photo.colorSpace ?: SRGB
        val picture = createBitmap(width, height, hasAlpha = false, colorSpace = space)
        val matrix = edit.projection(size).toMatrix()
        matrix.postTranslate(-crop.left.toFloat(), -crop.top.toFloat())
        matrix.postScale(width / crop.width.toFloat(), height / crop.height.toFloat())
        // Repeats the outermost pixels where rounding reaches over the edge, as the server does.
        val shader = BitmapShader(photo, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
        shader.setLocalMatrix(matrix)
        val paint = Paint(Paint.FILTER_BITMAP_FLAG)
        paint.shader = shader
        if (edit.perspective.isNeutral) Canvas(picture).drawPaint(paint) else picture.drawFine(paint)
        return picture
    }

    /** Fills this with [paint], four points for a pixel: a perspective leaves out rows and columns where it shrinks. */
    private fun Bitmap.drawFine(paint: Paint) {
        val strip = createBitmap(2 * width, 2 * min(STRIP, height), hasAlpha = false, colorSpace = colorSpace ?: SRGB)
        val (fine, canvas) = Canvas(strip) to Canvas(this)
        val filter = Paint(Paint.FILTER_BITMAP_FLAG)
        for (first in 0 until height step STRIP) {
            fine.withTranslation(y = -2f * first) {
                scale(2f, 2f)
                drawPaint(paint)
            }
            canvas.withTranslation(y = first.toFloat()) {
                scale(0.5f, 0.5f)
                drawBitmap(strip, 0f, 0f, filter)
            }
        }
        strip.recycle()
    }
}

/** By how much to shrink each side of an image of this [size] so that no more than [pixels] are left. */
private fun sampleWithin(
    pixels: Int,
    size: Size,
): Int = ceil(sqrt(size.width.toDouble() * size.height / pixels)).toInt()

internal fun Projection.toMatrix(): Matrix = Matrix().apply { setValues(numbers.map(Double::toFloat).toFloatArray()) }
