package elea.android.ui.photos.edit

import elea.core.Mask
import elea.core.PhotoDraft
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.engine.Colour
import elea.engine.Stage
import kotlinx.serialization.json.Json

/** The most steps the editor keeps, which is as many as the server takes with one edit. */
private const val MOST_STEPS = 200

/** The server has all fields of an edit, and a later one maybe more. */
internal val EDITS =
    Json {
        encodeDefaults = true
        ignoreUnknownKeys = true
    }

/** An edit on its way: how the photo is turned and cropped, its light and colour, and those that parts of it have. */
internal data class Step(
    val draft: PhotoDraft,
    val colour: Colour = Colour.PLAIN,
    val masks: List<Mask> = emptyList(),
) {
    val isOriginal: Boolean
        get() = draft.edit.isLike(PhotoEdit.NONE) && colour == Colour.PLAIN && masks.isEmpty()

    val stage: Stage get() = Stage(EDITS.encodeToString(draft.edit), colour.text, masks, isKnown = true)

    /** What its light and colour are drawn by, without what comes last. */
    val recipe: Recipe get() = Recipe(colour.withoutFinish(), masks.filterNot { it.isNeutral })

    /** Whether the photo shows the same in both. The ratio and the like are no part of it yet. */
    fun isLike(other: Step): Boolean =
        draft.edit.isLike(other.draft.edit) && colour == other.colour && masks == other.masks

    companion object {
        /** That has a photo of [size] show as at that [stage]. */
        fun of(
            stage: Stage,
            size: PhotoSize,
        ) = Step(PhotoDraft.of(EDITS.decodeFromString(stage.geometry), size), Colour.of(stage.colour), stage.masks)
    }
}

/**
 * The steps of an editor and which of them shows, as `crates/editing` keeps them. Going back only moves to another one:
 * nothing is taken out, so that the steps saved with the edit tell all of it.
 */
internal data class Trail(
    /** The first is the photo as it was opened. */
    val steps: List<Step>,
    /** For each of them the one an undo leads to. */
    val before: List<Int> = List(steps.size) { maxOf(it - 1, 0) },
    val at: Int = 0,
    /** Those a redo leads to, the next one last. */
    val ahead: List<Int> = emptyList(),
) {
    constructor(start: Step) : this(listOf(start))

    val shown: Step get() = steps[at]
    val canUndo: Boolean get() = at > 0
    val canRedo: Boolean get() = ahead.isNotEmpty()

    /** Goes on to a [step], unless the photo shows as that already. */
    fun with(step: Step): Trail {
        if (step.isLike(shown)) return copy(steps = steps.toMutableList().also { it[at] = step })
        // The one gone back to follows those left behind, so that the steps read in order.
        val isBack = at != steps.lastIndex
        val told = if (isBack) steps + shown else steps
        val links = if (isBack) before + before[at] else before
        return Trail(told + step, links + told.lastIndex, told.size).within(MOST_STEPS)
    }

    /** Without the oldest steps beyond [most], but always with the first. What led to one of them leads to the first. */
    private fun within(most: Int): Trail {
        val gone = steps.size - most
        if (gone <= 0) return this
        val links = before.drop(1 + gone).map { maxOf(it - gone, 0) }
        return Trail(steps.take(1) + steps.drop(1 + gone), listOf(0) + links, at - gone)
    }

    fun undone(): Trail = if (canUndo) copy(at = before[at], ahead = ahead + at) else this

    fun redone(): Trail = if (canRedo) copy(at = ahead.last(), ahead = ahead.dropLast(1)) else this

    /** Goes to one of the [steps]; an undo leads on from there. */
    fun to(index: Int): Trail = if (index == at) this else copy(at = index, ahead = emptyList())

    /** What the server is told of how the photo came to be what it shows. */
    fun toSend(): String = Stage.steps(steps.map { it.stage }, at)
}
