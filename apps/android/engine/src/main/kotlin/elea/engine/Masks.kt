package elea.engine

import elea.core.BrushStroke
import elea.core.Mask
import elea.core.MaskKind
import elea.core.Place
import kotlinx.serialization.Serializable

/** What a mask can change, in the order in which it is offered. */
public val MASK_SETTINGS: List<Setting> = Mask.AMOUNTS.map { Setting.valueOf(it.uppercase()) }

/** What holds of a mask by which it is dragged, in the order of `crates/android`. */
public enum class MaskGrip {
    /** All of it, by its middle. */
    WHOLE,

    /** The end of a gradient up to which all of it is. */
    FROM,
    TO,

    /** The left or right side of a circle, and the upper or lower one. */
    WIDTH,
    HEIGHT,

    /** Its edge, which makes it larger in its shape. */
    EDGE,

    /** The top, which turns it. */
    TOP,
}

/** What a mask is called: its kind, and its number among those of that kind in the photo. */
@Serializable
public data class MaskName(
    val kind: MaskKind,
    val number: Int,
)

private val Setting.field get() = name.lowercase()

/** One of the [MASK_SETTINGS]. */
public operator fun Mask.get(setting: Setting): Double = adjustments[setting.field] ?: 0.0

public fun Mask.with(
    setting: Setting,
    value: Double,
): Mask {
    require(setting in MASK_SETTINGS)
    val others = adjustments - setting.field
    return copy(adjustments = if (value == 0.0) others else others + (setting.field to value.coerceIn(setting.range)))
}

public val Mask.changesDetail: Boolean
    get() = listOf(Setting.TEXTURE, Setting.CLARITY, Setting.DEHAZE).any { this[it] != 0.0 }

/** With what it is held by at a [place]. */
public fun Mask.dragged(
    grip: MaskGrip,
    place: Place,
): Mask = shaped(Native.draggedMask(shape, grip.ordinal, place.x, place.y))

/** With its circle turned clockwise. */
public fun Mask.turned(degrees: Double): Mask = shaped(Native.turnedMask(shape, degrees))

/** The place on the edge of its circle on the way from the middle to a [place]. */
public fun Mask.edgeTowards(place: Place): Place =
    Native.maskEdge(shape, place.x, place.y).let { (x, y) -> Place(x, y) }

/** Where its shape is on a photo of [width] by [height] pixels with an edit of this [geometry]; null without one. */
public fun Mask.outline(
    geometry: String,
    width: Int,
    height: Int,
): MaskOutline? {
    if (kind == MaskKind.BRUSH) return null
    val reach = (width + height).toDouble()
    val numbers = Native.maskOutline(shape, geometry, width, height, reach)
    return MaskOutline(kind, numbers.asList().chunked(2) { (x, y) -> Place(x, y) })
}

/** Without its strokes, which are many and no part of how it is dragged. */
private val Mask.shape: String get() = FORMAT.encodeToString(Mask(gradient, circle))

private fun Mask.shaped(text: String): Mask {
    val shape = FORMAT.decodeFromString<Mask>(text)
    return copy(gradient = shape.gradient, circle = shape.circle)
}

private val Mask.text: String get() = FORMAT.encodeToString(this)

/** A gradient or a circle that changes nothing yet, in the middle of what an edit of this [geometry] shows. */
public fun newMask(
    kind: MaskKind,
    geometry: String,
    width: Int,
    height: Int,
): Mask {
    require(kind != MaskKind.BRUSH) { "a mask of the brush begins with a stroke" }
    return FORMAT.decodeFromString(Native.newMask(kind == MaskKind.CIRCLE, geometry, width, height))
}

/** What the mask at this [index] is called. */
public fun List<Mask>.nameOf(index: Int): MaskName {
    val kind = this[index].kind
    return MaskName(kind, take(index + 1).count { it.kind == kind })
}

/** The shape of a mask in the frame of the crop, in pixels of the photo. */
public class MaskOutline internal constructor(
    kind: MaskKind,
    points: List<Place>,
) {
    /** Where the mask is dragged by what. */
    public val grips: List<Pair<MaskGrip, Place>>

    /** The lines of a gradient through its grips in their order, from one end to the other. */
    public val lines: List<Pair<Place, Place>>

    /** The edge of a circle, and within it the one up to which all of it is. */
    public val edges: List<List<Place>>

    init {
        val held = if (kind == MaskKind.CIRCLE) ROUND else STRAIGHT
        grips = held.zip(points)
        val rest = points.drop(held.size)
        lines = if (kind == MaskKind.GRADIENT) rest.chunked(2) { (from, to) -> from to to } else emptyList()
        edges = if (kind == MaskKind.CIRCLE) rest.chunked(rest.size / 2) else emptyList()
    }

    private companion object {
        val STRAIGHT = listOf(MaskGrip.WHOLE, MaskGrip.FROM, MaskGrip.TO)
        val ROUND = listOf(MaskGrip.WHOLE, MaskGrip.WIDTH, MaskGrip.WIDTH, MaskGrip.HEIGHT, MaskGrip.TOP)
    }
}

/** How a finger paints. */
@Serializable
public data class Brush(
    val size: Double = MIDDLE,
    /** On how many percent of the way to the middle a stroke fades. */
    val softness: Double = MIDDLE,
    val erases: Boolean = false,
) {
    /** Its radius in a photo whose longer side has [long] pixels of the screen, for which a larger brush paints finer. */
    public fun radiusOn(long: Double): Double = Native.brushRadius(size, long)

    /** The stroke along a [path] in at most so many points; null without any. */
    public fun strokeAlong(
        path: List<Place>,
        radius: Double,
        most: Int,
    ): BrushStroke? {
        val numbers = DoubleArray(path.size * 2) { path[it / 2].run { if (it % 2 == 0) x else y } }
        return Native.strokeAlong(numbers, radius, softness, erases, most)?.let { FORMAT.decodeFromString(it) }
    }

    public companion object {
        public const val MIDDLE: Double = 50.0
        public val SIZES: ClosedFloatingPointRange<Double> = 1.0..100.0

        /** How many points a further stroke of the mask at [index] may have, or of a new one after the last. */
        public fun roomIn(
            masks: List<Mask>,
            index: Int,
        ): Int = Native.strokeRoom(FORMAT.encodeToString(masks), index)
    }
}

/** What each of some cells of a photo has, in rows of [width]. */
public class Cells internal constructor(
    public val width: Int,
    public val bytes: ByteArray,
) {
    public val height: Int get() = bytes.size / width
}

/** How bright a photo is around each place, for the brightness ranges of its masks. */
public class BrightnessMap(
    width: Int,
    height: Int,
    space: Space,
) : PhotoMap {
    internal val number = Native.brightness(width, height, space.isDisplayP3)

    override fun add(
        pixels: ByteArray,
        rows: Rows,
    ): Unit = Native.surveyBrightness(number, pixels, rows.first, rows.count, rows.width, rows.height)

    /** The brightness is the root of the light of a pixel times the first number plus the second. */
    public fun texture(): Texture = Texture(Native.brightnessWidth(number), Native.brightnessMap(number))

    override fun close(): Unit = Native.closeBrightness(number)
}

/** Where the masks of a photo of this size are. It keeps what takes a while to work out. */
public class MaskPlaces(
    width: Int,
    height: Int,
) : AutoCloseable {
    internal val number = Native.maskPlaces(width, height)
    private val across by lazy { Native.coverageWidth(number) }

    /** How much of a [mask] is where, in 255 steps, without its brightness range. */
    public fun coverage(mask: Mask): Cells = Cells(across, Native.coverage(number, mask.text))

    /** The same as it shows: with the brightness range once there is a map for it, and a [stroke] that is being drawn. */
    public fun area(
        mask: Mask,
        stroke: BrushStroke?,
        brightness: BrightnessMap?,
    ): Cells {
        val drawn = stroke?.let { FORMAT.encodeToString(it) }
        return Cells(across, Native.maskArea(number, mask.text, drawn, brightness?.number ?: 0))
    }

    override fun close(): Unit = Native.closeMaskPlaces(number)
}

/** The [masks] of a photo with their [places], and the map their brightness ranges need if they have any. */
public class PhotoMasks(
    internal val masks: List<Mask>,
    internal val places: MaskPlaces,
    internal val brightness: BrightnessMap?,
)
