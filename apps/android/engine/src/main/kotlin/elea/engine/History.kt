package elea.engine

import elea.core.Mask
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A state a photo was in or is. */
@Serializable
public data class Stage(
    /** How it is turned and cropped: an edit in the JSON of the server. */
    val geometry: String,
    /** As [Colour.text]. */
    val colour: String,
    val masks: List<Mask> = emptyList(),
    /** Whether this app knows all that shows. Otherwise nobody can go back to it here. */
    val isKnown: Boolean,
) {
    internal val text: String get() = FORMAT.encodeToString(this)

    /** Whether the photo shows the same in both, by the same style. */
    public fun isSame(other: Stage): Boolean = Native.isSameStage(text, other.text)

    public companion object {
        /** What each of these [stages] of a photo changed in the one before; the first changed nothing. */
        public fun words(
            stages: List<Stage>,
            width: Int,
            height: Int,
        ): List<Words> = FORMAT.decodeFromString(Native.words(FORMAT.encodeToString(stages), width, height))

        /**
         * The steps to send with an edit, in the JSON of the server: how a photo came to be the one [at] that place of
         * its [stages] since it was opened, the last of them that one.
         */
        public fun steps(
            stages: List<Stage>,
            at: Int,
        ): String = Native.steps(FORMAT.encodeToString(stages), at)
    }
}

/** What a change did, in the few [phrases] that say most of it. */
@Serializable
public data class Words(
    val phrases: List<Phrase>,
    /** How many more there would be. */
    val more: Int,
)

/** As in `crates/editing`. */
@Serializable
public sealed interface Phrase {
    @Serializable
    @SerialName("nothing")
    public data object Unchanged : Phrase

    /** Something only a later version knows. */
    @Serializable
    @SerialName("unknown")
    public data object Unknown : Phrase

    @Serializable
    @SerialName("reset")
    public data object Reset : Phrase

    @Serializable
    @SerialName("undone")
    public data object Undone : Phrase

    /** The edit came from a duplicate that was merged into the photo. */
    @Serializable
    @SerialName("takenOver")
    public data object TakenOver : Phrase

    /** Light and colour of another photo. */
    @Serializable
    @SerialName("copied")
    public data class Copied(
        val style: StyleWords? = null,
    ) : Phrase

    /** Back to the version saved at that [moment], in seconds since 1970. */
    @Serializable
    @SerialName("back")
    public data class Back(
        val moment: Long,
    ) : Phrase

    @Serializable
    @SerialName("mirrored")
    public data object Mirrored : Phrase

    @Serializable
    @SerialName("turned")
    public data object Turned : Phrase

    @Serializable
    @SerialName("straightened")
    public data class Straightened(
        val degrees: Double,
    ) : Phrase

    @Serializable
    @SerialName("straightenedNot")
    public data object StraightenedNot : Phrase

    /** The perspective it has now, as the photo is seen. */
    @Serializable
    @SerialName("perspective")
    public data class InPerspective(
        val vertical: Double,
        val horizontal: Double,
    ) : Phrase

    @Serializable
    @SerialName("perspectiveNot")
    public data object PerspectiveNot : Phrase

    @Serializable
    @SerialName("cropped")
    public data object Cropped : Phrase

    /** To a ratio, such as 4 to 3, upright 3 to 4. */
    @Serializable
    @SerialName("croppedTo")
    public data class CroppedTo(
        val width: Int,
        val height: Int,
    ) : Phrase

    @Serializable
    @SerialName("croppedNot")
    public data object CroppedNot : Phrase

    @Serializable
    @SerialName("styled")
    public data class Styled(
        val style: StyleWords,
    ) : Phrase

    /** A preset of which no more than its [name] is known. */
    @Serializable
    @SerialName("preset")
    public data class Preset(
        val name: String,
    ) : Phrase

    @Serializable
    @SerialName("styleRemoved")
    public data object StyleRemoved : Phrase

    /** The [value] a setting has now. */
    @Serializable
    @SerialName("amount")
    public data class Amount(
        @SerialName("setting") private val number: Int,
        val value: Double,
    ) : Phrase {
        public val setting: Setting get() = Setting.entries[number]
    }

    @Serializable
    @SerialName("curve")
    public data object Curve : Phrase

    @Serializable
    @SerialName("ranges")
    public data object Ranges : Phrase

    @Serializable
    @SerialName("grading")
    public data object Grading : Phrase

    @Serializable
    @SerialName("maskAdded")
    public data class MaskAdded(
        val mask: MaskName,
    ) : Phrase

    @Serializable
    @SerialName("maskRemoved")
    public data class MaskRemoved(
        val mask: MaskName,
    ) : Phrase

    /** The [value] a setting of the [mask] has now. */
    @Serializable
    @SerialName("maskAmount")
    public data class MaskAmount(
        val mask: MaskName,
        @SerialName("setting") private val number: Int,
        val value: Double,
    ) : Phrase {
        public val setting: Setting get() = Setting.entries[number]
    }

    /** In where it is. */
    @Serializable
    @SerialName("maskChanged")
    public data class MaskChanged(
        val mask: MaskName,
    ) : Phrase
}

/** Which style it is and how strong. */
@Serializable
public data class StyleWords(
    /** The name of the preset, if it is one that had one. */
    val preset: String?,
    /** The key of a built-in look or the title of an imported one. */
    val look: String?,
    val isImported: Boolean,
    /** Whether light and colour are only corrected. */
    val isCorrection: Boolean,
    /** In percent. */
    val strength: Double,
    /** Whether it is laid on the photo as it is instead of fitted to it. */
    val isExact: Boolean,
)

/** The edits of a photo that is [width] by [height] pixels as displayed, from its history in the [JSON][json] of the server. */
public class History(
    json: String,
    width: Int,
    height: Int,
) : AutoCloseable {
    private val number = Native.history(json, width, height)

    /** The oldest first. */
    public val versions: List<Version> = FORMAT.decodeFromString(Native.versions(number))

    /** What the photo became with one of the [versions], or with that [step] on the way to it. */
    public fun stage(
        version: Int,
        step: Int? = null,
    ): Stage = FORMAT.decodeFromString(Native.stage(number, version, step ?: -1))

    override fun close(): Unit = Native.closeHistory(number)

    /** A saved edit. */
    @Serializable
    public data class Version(
        val id: Long,
        val words: Words,
        /** As in [Stage]. */
        val isKnown: Boolean,
        /** Null when nobody knows any more. */
        val author: String?,
        /** In seconds since 1970. */
        val createdAt: Long,
        val isUndone: Boolean,
        /** What the photo went through before it was saved, the last of them the version; none if that was a single one. */
        val steps: List<Step>,
    )

    @Serializable
    public data class Step(
        val words: Words,
        val isKnown: Boolean,
    )
}
