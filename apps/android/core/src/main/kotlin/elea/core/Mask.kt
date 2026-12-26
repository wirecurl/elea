package elea.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.DoubleArraySerializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement

/** The most masks of a photo. */
public const val MOST_MASKS: Int = 8

/** A place in the photo as its file is displayed, in parts of its longer side from its upper left corner. */
@Serializable(PlaceText::class)
public data class Place(
    val x: Double,
    val y: Double,
)

/** Two numbers, as the server has them. */
internal object PlaceText : KSerializer<Place> {
    private val numbers = DoubleArraySerializer()

    override val descriptor: SerialDescriptor = SerialDescriptor("elea.core.Place", numbers.descriptor)

    override fun serialize(
        encoder: Encoder,
        value: Place,
    ) = encoder.encodeSerializableValue(numbers, doubleArrayOf(value.x, value.y))

    override fun deserialize(decoder: Decoder): Place {
        val pair = decoder.decodeSerializableValue(numbers)
        if (pair.size != 2) throw SerializationException("a place has two numbers")
        return Place(pair[0], pair[1])
    }
}

public enum class MaskKind {
    GRADIENT,
    CIRCLE,
    BRUSH,
}

/** A part of a photo with light and colour of its own, as in the protocol crate (`masks.rs`). */
@Serializable
public data class Mask(
    val gradient: Gradient? = null,
    val circle: Circle? = null,
    val strokes: List<BrushStroke> = emptyList(),
    val inverted: Boolean = false,
    /** Only where the photo is so bright; null for everywhere. */
    val brightness: BrightnessRange? = null,
    /** What it adds to the light and colour of the photo by the name of each, without those it leaves as they are. */
    val adjustments: Map<String, Double> = emptyMap(),
) {
    val kind: MaskKind
        get() =
            when {
                gradient != null -> MaskKind.GRADIENT
                circle != null -> MaskKind.CIRCLE
                else -> MaskKind.BRUSH
            }

    /** Whether it changes nothing yet. */
    val isNeutral: Boolean get() = adjustments.values.all { it == 0.0 }

    public companion object {
        /** The names of what a mask can change, in the order in which it is offered. */
        public val AMOUNTS: List<String> =
            listOf(
                "exposure",
                "contrast",
                "highlights",
                "shadows",
                "whites",
                "blacks",
                "temperature",
                "tint",
                "saturation",
                "texture",
                "clarity",
                "dehaze",
            )

        /** The masks in the JSON of an edit; null when there is something about them that this app does not know. */
        public fun allKnown(masks: JsonElement): List<Mask>? =
            try {
                Json.decodeFromJsonElement<List<Mask>>(masks).takeIf { all ->
                    all.size <= MOST_MASKS && all.all { it.adjustments.keys.all(AMOUNTS::contains) }
                }
            } catch (_: SerializationException) {
                null
            }
    }
}

/** Whole up to a line and fading to nothing at another one. */
@Serializable
public data class Gradient(
    val from: Place,
    val to: Place,
)

@Serializable
public data class Circle(
    val centre: Place,
    /** Half its width and half its height. */
    val radii: Place,
    /** Clockwise, in degrees. */
    val angle: Double = 0.0,
    /** On how many percent of the way to its middle it fades. */
    val feather: Double,
)

@Serializable
public data class BrushStroke(
    val radius: Double,
    val softness: Double,
    val erases: Boolean = false,
    val points: List<Place>,
)

/** How bright the photo is where a mask is, from 0 to 100. */
@Serializable
public data class BrightnessRange(
    val low: Double,
    val high: Double,
) {
    public companion object {
        public val ALL: BrightnessRange = BrightnessRange(0.0, 100.0)
    }
}
