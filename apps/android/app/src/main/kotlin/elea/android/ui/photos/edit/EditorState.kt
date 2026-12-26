package elea.android.ui.photos.edit

import androidx.compose.animation.core.animate
import androidx.compose.foundation.MutatorMutex
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.util.lerp
import elea.android.ui.theme.Motion
import elea.core.CropBox
import elea.core.CropGrip
import elea.core.CropRatio
import elea.core.Mask
import elea.core.PhotoDraft
import elea.engine.Colour
import kotlin.math.min

/** Where the pixels of the turned photo are on the screen. */
internal data class Placement(
    val scale: Float,
    val origin: Offset,
) {
    fun rectOf(crop: CropBox): Rect =
        Rect(
            Offset(crop.left.toFloat(), crop.top.toFloat()) * scale + origin,
            Size(crop.width.toFloat(), crop.height.toFloat()) * scale,
        )

    companion object {
        /** Has [crop] fill the [room] as far as its shape allows, from its middle. */
        fun of(
            crop: CropBox,
            room: Rect,
        ): Placement {
            val scale = min(room.width / crop.width, room.height / crop.height).toFloat()
            return Placement(scale, room.center - Offset(crop.centreX.toFloat(), crop.centreY.toFloat()) * scale)
        }

        fun between(
            from: Placement,
            to: Placement,
            part: Float,
        ) = Placement(
            lerp(from.scale, to.scale, part),
            Offset(lerp(from.origin.x, to.origin.x, part), lerp(from.origin.y, to.origin.y, part)),
        )
    }
}

/** How the photo differs on the screen from where it comes to rest. */
internal data class Swing(
    val degrees: Float = 0f,
    val scaleX: Float = 1f,
    val scale: Float = 1f,
) {
    /** What is left of it after a [part] of the way. */
    fun after(part: Float) = Swing(lerp(degrees, 0f, part), lerp(scaleX, 1f, part), lerp(scale, 1f, part))
}

/** The edit a user makes of a photo: the [trail] of its steps, and what a gesture makes of the last one meanwhile. */
@Stable
internal class EditorState(
    trail: Trail,
) {
    var trail by mutableStateOf(trail)
        private set

    /** What a gesture shows until it ends and is a step. */
    private var live: Step? by mutableStateOf(null)
    val now: Step get() = live ?: trail.shown

    /** Whether something is being dragged. */
    val isMoving: Boolean get() = live != null
    val draft: PhotoDraft get() = now.draft
    val colour: Colour get() = now.colour
    val masks: List<Mask> get() = now.masks
    val canUndo: Boolean get() = trail.canUndo
    val canRedo: Boolean get() = trail.canRedo

    constructor(start: Step) : this(Trail(start))

    /** Whether the photo shows without the edit, or without its light and colour where those are changed. */
    var compares by mutableStateOf(false)

    /** What the photo is shown on, and what of it is left free around the crop. */
    var stage by mutableStateOf(Rect.Zero)
    var margin by mutableFloatStateOf(0f)

    /** The room the crop is shown in. */
    val room: Rect get() = stage.deflate(margin)

    var swing by mutableStateOf(Swing())
        private set

    /** Where the photo stays while a side of the crop is dragged over it, and what it settles from afterwards. */
    private var held: Placement? by mutableStateOf(null)
    private var settled by mutableFloatStateOf(0f)

    /** Only one thing moves the photo at a time, the last one that wants to. */
    private val moves = MutatorMutex()

    val isChanged: Boolean get() = !now.isLike(trail.steps.first())

    val isOriginal: Boolean get() = now.isOriginal

    /** Whether light and colour are those of the file everywhere. */
    val isPlain: Boolean get() = colour == Colour.PLAIN && masks.all { it.isNeutral }

    val placement: Placement
        get() {
            val rest = Placement.of(draft.crop, room)
            return held?.let { Placement.between(it, rest, settled) } ?: rest
        }

    /** Begins what counts as one step, however long it takes, until [end]. */
    fun begin() {
        live = now
    }

    fun show(draft: PhotoDraft) = show(now.copy(draft = draft))

    fun show(colour: Colour) = show(now.copy(colour = colour))

    fun show(step: Step) {
        live = step
    }

    fun end() {
        live?.let { trail = trail.with(it) }
        live = null
    }

    /** Goes on to [draft] in one step. */
    fun change(draft: PhotoDraft) = change(now.copy(draft = draft))

    /** Goes on to [colour] in one step. */
    fun change(colour: Colour) = change(now.copy(colour = colour))

    /** Goes on to these [masks] in one step. */
    fun change(masks: List<Mask>) = change(now.copy(masks = masks))

    /** Goes on to [step], once what a gesture made is one, too. */
    fun change(step: Step) = move { it.with(step) }

    fun undo() = move(Trail::undone)

    fun redo() = move(Trail::redone)

    /** Shows one of the steps of the [trail] again. */
    fun goTo(step: Int) = move { it.to(step) }

    /** As if nothing had been done since the [trail] was this one. */
    fun takeBack(trail: Trail) = move { trail }

    private fun move(on: (Trail) -> Trail) {
        end()
        trail = on(trail)
    }

    /** Back to the photo as its file is. */
    fun reset() = change(Step(PhotoDraft(draft.size)))

    /** Turns the photo clockwise by [quarters], 1 or -1, which shows as a motion. */
    suspend fun turn(quarters: Int) {
        val scale = Placement.of(draft.crop, room).scale
        change(draft.turned(quarters))
        swing(Swing(degrees = -90f * quarters, scale = scale / Placement.of(draft.crop, room).scale))
    }

    suspend fun mirror() {
        change(draft.flipped())
        swing(Swing(scaleX = -1f))
    }

    private suspend fun swing(from: Swing) {
        swing = from
        moves.mutate {
            held = null
            try {
                animate(0f, 1f, animationSpec = Motion.control()) { value, _ -> swing = from.after(value) }
            } finally {
                swing = Swing()
            }
        }
    }

    /** Has the photo stay where it is while its crop changes. */
    fun hold() {
        held = placement
        settled = 0f
    }

    /** Lets the crop go back into the middle, as large as there is room for. */
    suspend fun settle() {
        val from = held ?: return
        moves.mutate {
            animate(0f, 1f, animationSpec = Motion.control()) { value, _ -> if (held === from) settled = value }
            if (held === from) held = null
        }
    }

    companion object {
        val Saver: Saver<EditorState, Any> =
            Saver(save = { KeptTrail.save(it.trail) }, restore = { EditorState(KeptTrail.restore(it)) })
    }
}

/**
 * The side or corner of a crop at [box] that a finger at [point] takes hold of from up to [reach] away. The middle third
 * of a narrow crop is left for moving it.
 */
internal fun gripAt(
    point: Offset,
    box: Rect,
    reach: Float,
): CropGrip? {
    fun side(
        at: Float,
        from: Float,
        to: Float,
    ): Int? {
        val inside = min(reach, (to - from) / 3)
        return when {
            at < from - reach || at > to + reach -> null
            at < from + inside -> -1
            at > to - inside -> 1
            else -> 0
        }
    }
    val across = side(point.x, box.left, box.right) ?: return null
    val down = side(point.y, box.top, box.bottom) ?: return null
    return CropGrip(across, down).takeIf { across != 0 || down != 0 }
}
