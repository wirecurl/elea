package elea.android.ui.photos.edit

import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import elea.core.BrushStroke
import elea.core.MOST_MASKS
import elea.core.Mask
import elea.core.MaskKind
import elea.core.PhotoDraft
import elea.engine.Brush
import elea.engine.MaskName
import elea.engine.MaskOutline
import elea.engine.Setting
import elea.engine.dragged
import elea.engine.nameOf
import elea.engine.newMask
import elea.engine.outline
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** What there is to a mask that a slider changes: where it is, and then what it adds to a [setting] of the photo. */
internal enum class MaskPart(
    val setting: Setting? = null,
) {
    BRIGHTNESS,
    FEATHER,
    EXPOSURE(Setting.EXPOSURE),
    CONTRAST(Setting.CONTRAST),
    HIGHLIGHTS(Setting.HIGHLIGHTS),
    SHADOWS(Setting.SHADOWS),
    WHITES(Setting.WHITES),
    BLACKS(Setting.BLACKS),
    TEMPERATURE(Setting.TEMPERATURE),
    TINT(Setting.TINT),
    SATURATION(Setting.SATURATION),
    TEXTURE(Setting.TEXTURE),
    CLARITY(Setting.CLARITY),
    DEHAZE(Setting.DEHAZE),
}

/** What an editor does with the masks of its photo: which of them and what of it is chosen, and how the brush paints. */
@Stable
internal class MaskTool(
    private val state: EditorState,
    view: View = View(),
) {
    @Serializable
    data class View(
        val index: Int = 0,
        /** Whether the next stroke begins another mask. */
        val begins: Boolean = false,
        /** Whether a finger paints in the chosen one. */
        val paints: Boolean = false,
        val showsArea: Boolean = false,
        val part: MaskPart = MaskPart.EXPOSURE,
        val brush: Brush = Brush(),
    )

    private var view by mutableStateOf(view)
    private val masks get() = state.masks

    /** Whether the photo has room for another mask. */
    val canAdd: Boolean get() = masks.size < MOST_MASKS

    /** Whether the next stroke begins a mask, as it does again when the first one was undone. */
    val begins: Boolean get() = canAdd && (view.begins || (view.paints && view.index >= masks.size))

    /** Which mask is chosen, the one after the last while the brush is to begin that; -1 without any. */
    val index: Int get() = if (begins) masks.size else view.index.coerceAtMost(masks.lastIndex)

    /** Null also while it has yet to begin. */
    val mask: Mask? get() = masks.getOrNull(index)

    /** What they are called, also the one that is to begin. */
    val names: List<MaskName>
        get() = (if (begins) masks + Mask() else masks).let { all -> all.indices.map(all::nameOf) }

    val paints: Boolean get() = begins || (view.paints && mask != null)
    val brush: Brush get() = view.brush

    val parts: List<MaskPart>
        get() = MaskPart.entries.filter { it != MaskPart.FEATHER || mask?.circle != null }
    val part: MaskPart get() = view.part.takeIf { it in parts } ?: MaskPart.EXPOSURE

    /** Whether the user wants to see where the mask is. */
    val showsArea: Boolean get() = view.showsArea

    /** Whether its controls show. */
    var isOpen by mutableStateOf(false)

    /** The stroke that is being drawn. */
    var stroke: OpenStroke? by mutableStateOf(null)
        private set

    /** Whether its size or how soft it is just changes, which has to be seen on the photo. */
    var isSizing by mutableStateOf(false)
    private var drags by mutableStateOf(false)

    /** Whether where the mask is just changes. */
    val reshapes: Boolean get() = stroke != null || (state.isMoving && (drags || part.setting == null))

    /** What to show as the area of the mask. Under its red no change of light or colour could be seen. */
    val area: MaskArea?
        get() {
            val isSeen = reshapes || (view.showsArea && !state.isMoving)
            if (!isOpen || !isSeen || state.compares) return null
            val stroke = stroke
            val mask = mask ?: if (stroke == null) return null else Mask()
            return MaskArea(mask, stroke, room)
        }

    /** How many points a further stroke may have. */
    val room: Int by derivedStateOf { Brush.roomIn(masks, index) }

    /** The shape of the mask in the frame of the crop, in pixels of the photo; null without one. */
    val outline: MaskOutline? by derivedStateOf {
        val (width, height) = state.draft.size
        mask?.outline(state.draft.geometry, width, height)
    }

    /** The edit with this [mask] in place of the chosen one, or as it is when that was just undone under a slider. */
    fun with(mask: Mask): Step {
        val chosen = index
        return state.now.copy(masks = masks.mapIndexed { index, other -> if (index == chosen) mask else other })
    }

    /** Goes on with a new mask of a [kind] that has a shape. */
    fun add(kind: MaskKind) {
        val (width, height) = state.draft.size
        add(newMask(kind, state.draft.geometry, width, height))
    }

    private fun add(mask: Mask) {
        if (!canAdd) return
        state.change(masks + mask)
        view = view.copy(index = masks.lastIndex, begins = false, paints = false, showsArea = true)
    }

    /** Has the next stroke begin a mask. */
    fun beginBrush() {
        view = view.copy(begins = true, showsArea = true, brush = view.brush.copy(erases = false))
    }

    fun choose(index: Int) {
        if (index != this.index) view = view.copy(index = index, begins = false, paints = false)
    }

    fun choose(part: MaskPart) {
        view = view.copy(part = part)
    }

    fun paint(isOn: Boolean) {
        view = view.copy(begins = false, paints = isOn, showsArea = view.showsArea || isOn)
    }

    fun change(brush: Brush) {
        view = view.copy(brush = brush)
    }

    fun showArea(isShown: Boolean) {
        view = view.copy(showsArea = isShown)
    }

    fun invert() {
        mask?.let { state.change(with(it.copy(inverted = !it.inverted))) }
    }

    fun duplicate() {
        mask?.let(::add)
    }

    fun delete() {
        val gone = index
        if (mask == null) return
        state.change(masks.filterIndexed { index, _ -> index != gone })
        view = view.copy(index = (gone - 1).coerceAtLeast(0), paints = false)
    }

    /** What a finger that landed [at] a point does to the mask; null if that is nothing. */
    fun strokeAt(
        at: Offset,
        map: StageMap,
        reach: MaskReach,
    ): Stroke? {
        if (paints) return if (room > 0) PaintStroke(at, map) else null
        val mask = mask ?: return null
        return shapeOn(map, reach.gap)?.heldAt(at, mask, map, reach)?.let { ShapeStroke(mask, it, map) }
    }

    /** Where the shape of the mask is on the screen, with what turns a circle by a [gap] away from it. */
    fun shapeOn(
        map: StageMap,
        gap: Float,
    ): MaskShape? = outline?.let { MaskShape(it, map, gap) }

    /** Moves what a finger holds of the [mask] along with it, which is one step of the edit. */
    private inner class ShapeStroke(
        private val mask: Mask,
        private val held: MaskShape.Held,
        private val map: StageMap,
    ) : Stroke {
        private val before = state.trail
        private var from = Offset.Zero

        override fun begin(at: Offset) {
            from = at
            state.begin()
            drags = true
        }

        override fun move(
            to: Offset,
            isSure: Boolean,
        ) {
            // Another finger can undo the mask meanwhile.
            if (state.isMoving) state.show(with(mask.dragged(held.grip, map.placeAt(held.at + (to - from)))))
        }

        override fun end() {
            state.end()
            drags = false
        }

        override fun cancel() {
            state.takeBack(before)
            drags = false
        }
    }

    /** Paints along the way of a finger that landed [at] a point. */
    private inner class PaintStroke(
        at: Offset,
        private val map: StageMap,
    ) : Stroke {
        private val radius = brush.radiusOn(map.longAt(at))
        private var path = listOf(map.placeAt(at))

        override fun begin(at: Offset) = move(at, isSure = false)

        override fun move(
            to: Offset,
            isSure: Boolean,
        ) {
            val place = map.placeAt(to)
            if (place != path.last()) path = path + place
            stroke = OpenStroke(brush, radius, path, OpenStroke.Finger(to, (radius * map.longAt(to)).toFloat()))
        }

        override fun end() {
            stroke?.within(room)?.let(::keep)
            stroke = null
        }

        override fun cancel() {
            stroke = null
        }

        private fun keep(stroke: BrushStroke) {
            val mask = mask
            if (mask != null) return state.change(with(mask.copy(strokes = mask.strokes + stroke)))
            state.change(masks + Mask(strokes = listOf(stroke)))
            view = view.copy(index = masks.lastIndex, begins = false, paints = true)
        }
    }

    companion object {
        fun saver(state: EditorState): Saver<MaskTool, String> =
            Saver(
                save = { Json.encodeToString(it.view) },
                restore = { MaskTool(state, Json.decodeFromString(it)) },
            )
    }
}

private val PhotoDraft.geometry: String get() = EDITS.encodeToString(edit)
