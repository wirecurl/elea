package elea.android.ui.photos.edit

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withMatrix
import elea.android.R
import elea.core.BrightnessRange
import elea.core.Mask
import elea.core.PhotoSize
import elea.engine.Cells
import elea.engine.Colour
import elea.engine.DetailMap
import elea.engine.Development
import elea.engine.Fineness
import elea.engine.LookTable
import elea.engine.PhotoMasks
import elea.engine.Setting
import elea.engine.Space
import elea.engine.Texture
import elea.engine.get
import java.nio.ByteBuffer

/** Has the graphics chip do it, by tables from the same code as on the server. */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
internal class ShaderDeveloper(
    private val negative: Negative,
    resources: Resources,
) : Developer {
    private val photo = negative.own
    private val shader =
        RuntimeShader(resources.openRawResource(R.raw.develop).bufferedReader().use { it.readText() }).apply {
            val toLight = photo.space.rgb.transform
            setFloatUniform("luminance", toLight[1], toLight[4], toLight[7])
            setFloatUniform("toSrgb", product(Space.SRGB.rgb.inverseTransform, toLight))
        }
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val map by lazy { photo.lightMap().use { it.texture().toBitmap() } }
    private val detail = lazy { photo.detailMap().use(::DetailBitmaps) }
    private val ground = MaskGround(photo)
    private val brightness by lazy { ground.brightness.texture().toBitmap() }
    private val covering = Any()

    /** Where the last masks were, and what the shader reads that from. */
    private var covered: Pair<List<Mask>, Bitmap>? = null

    override fun prepareDetail() {
        detail.value
    }

    override fun develop(
        recipe: Recipe,
        table: LookTable?,
        isExact: Boolean,
    ): Shown? {
        val (colour, masks) = recipe
        val fineness = if (isExact) Fineness.FINE else Fineness.LIVE
        val drawn = if (masks.isEmpty()) null else PhotoMasks(masks, ground.places, brightness = null)
        val development =
            Development.of(colour.adjustments, photo.space, light = null, detail = null, table, fineness, drawn)
                ?: return null
        return Developed(
            development.use { it.tables(1 + masks.size) },
            fineness,
            if (recipe.evensLight) map else null,
            if (recipe.changesDetail) detail.value else null,
            colour,
            if (masks.isEmpty()) null else Masks(masks, coverageOf(masks), if (recipe.hasRanges) brightness else null),
        )
    }

    private fun coverageOf(masks: List<Mask>): Bitmap =
        synchronized(covering) {
            // Whatever else is changed about them is no part of where they are.
            val shapes = masks.map { it.copy(brightness = null, adjustments = emptyMap()) }
            covered?.takeIf { it.first == shapes }?.second
                ?: shapes.map(ground.places::coverage).toBitmap().also { covered = shapes to it }
        }

    override fun draw(area: MaskArea): Bitmap = ground.draw(area)

    override fun close() = ground.close()

    /** Masks as the shader takes them: red, green and blue are three of them, and then come the next. */
    private class Masks(
        masks: List<Mask>,
        val coverage: Bitmap,
        val brightness: Bitmap?,
    ) {
        val planes = (masks.size + CHANNELS - 1) / CHANNELS
        val low = FloatArray(MOST_PLANES * CHANNELS)
        val high = FloatArray(MOST_PLANES * CHANNELS) { 1f }

        /** What each adds to the amounts of the photo, those of a plane in the columns of a matrix. */
        val more = FloatArray(MOST_PLANES * COLUMNS * COLUMNS)

        init {
            for ((index, mask) in masks.withIndex()) {
                val range = mask.brightness ?: BrightnessRange.ALL
                low[index] = (range.low / 100).toFloat()
                high[index] = (range.high / 100).toFloat()
                val column = (index / CHANNELS * COLUMNS + index % CHANNELS) * COLUMNS
                amountsOf(mask::get).copyInto(more, column)
            }
        }
    }

    private inner class Developed(
        private val table: Bitmap,
        private val fineness: Fineness,
        private val map: Bitmap?,
        private val detail: DetailBitmaps?,
        colour: Colour,
        private val masks: Masks?,
    ) : Shown {
        private val evenLight = (colour[Setting.EVEN_LIGHT] / 100).toFloat()
        private val amounts = amountsOf(colour::get)

        override fun drawOn(
            canvas: Canvas,
            matrix: Matrix,
            size: PhotoSize,
            scale: Float,
        ) {
            // There is one shader for all of them, so each gives it its own numbers.
            shader.setInputBuffer("table", table.toShader(BitmapShader.FILTER_MODE_NEAREST))
            shader.setFloatUniform("tableSize", fineness.size.toFloat())
            // It has to have some maps, also when it does not look at them.
            shader.setMap("map", map ?: table)
            shader.setMap("areas", detail?.areas ?: table)
            shader.setMap("fine", detail?.fine ?: table)
            shader.setFloatUniform("haze", detail?.haze ?: FloatArray(HAZE))
            shader.setFloatUniform("amounts", amounts)
            shader.setFloatUniform("evenLight", evenLight)
            shader.setMap("brightness", masks?.brightness ?: table)
            shader.setMap("coverage", masks?.coverage ?: table)
            shader.setIntUniform("planes", masks?.planes ?: 0)
            masks?.run {
                shader.setFloatUniform("low", low)
                shader.setFloatUniform("high", high)
                shader.setFloatUniform("more", more)
            }
            for (piece in negative.piecesOn(canvas, photo, matrix, size, scale)) {
                val (pixels, lie) = piece.bitmap to piece.lie
                shader.setInputBuffer("photo", pixels.toShader(BitmapShader.FILTER_MODE_LINEAR))
                shader.setFloatUniform("corner", lie.corner.x, lie.corner.y)
                shader.setFloatUniform("across", lie.across.x, lie.across.y)
                shader.setFloatUniform("down", lie.down.x, lie.down.y)
                paint.shader = shader
                canvas.withMatrix(lie.placed(matrix, size)) {
                    drawRect(0f, 0f, pixels.width.toFloat(), pixels.height.toFloat(), paint)
                }
            }
        }
    }
}

/** Numbers there are of haze. */
private const val HAZE = 4

/** Masks the shader reads from the colours of one place, and the most planes of so many it takes. */
private const val CHANNELS = 3
private const val MOST_PLANES = 3

/** Of a matrix of the shader. */
private const val COLUMNS = 4

private class DetailBitmaps(
    map: DetailMap,
) {
    val areas = map.areas().toBitmap()
    val fine = map.fine().toBitmap()
    val haze = map.haze()
}

/** Texture, clarity and dehazing in parts of 1, and exposure in stops. */
private fun amountsOf(value: (Setting) -> Double): FloatArray =
    FloatArray(COLUMNS) { index ->
        val detail = Recipe.DETAILS.getOrNull(index)
        (if (detail == null) value(Setting.EXPOSURE) else value(detail) / 100).toFloat()
    }

/** The first so many tables side by side. */
private fun Development.tables(count: Int): Bitmap {
    val tables = List(count) { texture(it) }
    val (width, height) = tables.first().run { width to height }
    val all = createBitmap(width * count, height, Bitmap.Config.RGBA_F16)
    val canvas = Canvas(all)
    tables.forEachIndexed { index, table ->
        canvas.drawBitmap(table.toBitmap(), (index * width).toFloat(), 0f, copying)
    }
    return all
}

/** Three masks in the colours of each plane, one plane below the other. */
private fun List<Cells>.toBitmap(): Bitmap {
    val (width, height) = first().run { width to height }
    val planes = chunked(CHANNELS)
    val texels = ByteArray(planes.size * width * height * Int.SIZE_BYTES)
    for ((plane, masks) in planes.withIndex()) {
        val first = plane * width * height * Int.SIZE_BYTES
        masks.forEachIndexed { channel, mask ->
            mask.bytes.forEachIndexed { cell, covered -> texels[first + cell * Int.SIZE_BYTES + channel] = covered }
        }
    }
    for (alpha in Int.SIZE_BYTES - 1 until texels.size step Int.SIZE_BYTES) texels[alpha] = -1
    return createBitmap(width, planes.size * height).also { it.copyPixelsFromBuffer(ByteBuffer.wrap(texels)) }
}

/** Has the shader find the [map] of a photo between the middles of its cells. */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private fun RuntimeShader.setMap(
    name: String,
    map: Bitmap,
) {
    setInputBuffer(name, map.toShader(BitmapShader.FILTER_MODE_LINEAR))
    setFloatUniform("${name}Size", map.width.toFloat(), map.height.toFloat())
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private fun Bitmap.toShader(filter: Int) =
    BitmapShader(this, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).also { it.filterMode = filter }

private fun Texture.toBitmap(): Bitmap =
    createBitmap(width, height, Bitmap.Config.RGBA_F16).also { it.copyPixelsFromBuffer(ByteBuffer.wrap(texels)) }

/** The matrix that does what [before] does and then what [after] does, all three column by column. */
private fun product(
    after: FloatArray,
    before: FloatArray,
) = FloatArray(9) { place ->
    val (column, row) = place / 3 to place % 3
    (0..2).sumOf { (after[it * 3 + row] * before[column * 3 + it]).toDouble() }.toFloat()
}
