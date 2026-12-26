package elea.android.ui.photos.edit

import android.graphics.Matrix
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import elea.android.R
import elea.core.PhotoDraft
import elea.core.PhotoEdit
import elea.engine.Colour
import kotlinx.coroutines.launch

/** The shortest and the longest way over the photo from one end of a dial to the other. */
private val ShortestWay = 280.dp
private val LongestWay = 640.dp

/**
 * What the edit leaves of the photo in the [darkroom], enlarged by two fingers as [zoom] says. A finger that lies still
 * has it show without the light and colour of the edit, and one that moves turns the [dial]; [onTurn] tells of that. What
 * the [masks] take of the fingers comes first.
 */
@Composable
internal fun PhotoStage(
    state: EditorState,
    darkroom: Darkroom,
    grain: GrainLayer,
    zoom: StageZoom,
    dial: Dial?,
    modifier: Modifier = Modifier,
    masks: MaskTool? = null,
    onTurn: (Boolean) -> Unit = {},
) {
    val vignette = remember { VignetteLayer() }
    val haptics = LocalHapticFeedback.current
    val edges = rememberEdges()
    val scope = rememberCoroutineScope()
    val now by rememberUpdatedState(dial)
    val turn by rememberUpdatedState(onTurn)
    val tool by rememberUpdatedState(masks)
    val reach = rememberMaskReach()
    Canvas(
        modifier
            .clipToBounds()
            .graphicsLayer { renderEffect = grain.effect(state, zoom) }
            .onSizeChanged {
                state.stage = Rect(Offset.Zero, Size(it.width.toFloat(), it.height.toFloat()))
            }.onGloballyPositioned { edges.place = it }
            .comparable(state)
            .pointerInput(state, zoom, haptics, reach) {
                detectTouches(
                    object : Touches {
                        override fun stroke(at: Offset): Stroke? {
                            if (at in edges) return null
                            tool?.run {
                                val stroke = strokeAt(at, stageMap(), reach)
                                if (stroke != null || paints) return stroke
                            }
                            val way = size.width.toFloat().coerceIn(ShortestWay.toPx(), LongestWay.toPx())
                            val tick = haptics::performHapticFeedback
                            return now?.let { DialStroke(state, it, way, density, turn, tick) }
                        }

                        override fun tap(at: Offset): Boolean {
                            val painter = tool?.takeIf { it.paints } ?: return false
                            painter.strokeAt(at, stageMap(), reach)?.run {
                                begin(at)
                                end()
                            }
                            return true
                        }

                        private fun stageMap() = StageMap(state.draft, zoom.placementOf(state))

                        override fun hold(isHeld: Boolean) {
                            state.compares = isHeld
                        }

                        override fun pinch(
                            centre: Offset,
                            distance: Offset,
                            factor: Float,
                        ) = zoom.pinch(state, centre, distance, factor)
                    },
                    onTouch = { scope.launch { zoom.hold() } },
                    onDoubleTap = { scope.launch { zoom.toggle(state, it) } },
                )
            },
    ) {
        if (state.room.isEmpty || grain.run { drawGrained(state, zoom) }) return@Canvas
        val photo = (if (state.compares) darkroom.plain else darkroom.shown) ?: return@Canvas
        val placement = zoom.placementOf(state)
        val crop = placement.rectOf(state.draft.crop)
        clipRect(crop.left, crop.top, crop.right, crop.bottom) {
            state.run { drawEdit(draft, colour, placement, swing, photo, vignette.takeUnless { compares }) }
        }
    }
}

/** Where at the sides of the screen a swipe is one of the system, for what is at a [place] of its own. */
private class Edges(
    private val sides: () -> Pair<Int, Int>,
) {
    var place: LayoutCoordinates? = null

    operator fun contains(at: Offset): Boolean {
        val place = place?.takeIf { it.isAttached } ?: return false
        val (left, right) = sides()
        val x = place.localToRoot(at).x
        return x < left || x >= place.findRootCoordinates().size.width - right
    }
}

@Composable
private fun rememberEdges(): Edges {
    val gestures = WindowInsets.systemGestures
    val (density, direction) = LocalDensity.current to LocalLayoutDirection.current
    return remember(gestures, density, direction) {
        Edges { gestures.getLeft(density, direction) to gestures.getRight(density, direction) }
    }
}

/** Lets a screen reader, which holds nothing, switch between the edit and the photo without light and colour. */
@Composable
private fun Modifier.comparable(state: EditorState): Modifier {
    val name = stringResource(R.string.edit_photo)
    val label = stringResource(R.string.edit_compare_switch)
    val shows = stringResource(if (state.compares) R.string.edit_shows_plain else R.string.edit_shows_edit)
    return semantics {
        contentDescription = name
        stateDescription = shows
        onClick(label) {
            state.compares = !state.compares
            true
        }
    }
}

/** The photo as it is without the edit, all of it. */
internal fun DrawScope.drawOriginal(
    state: EditorState,
    photo: Shown,
) {
    val whole = PhotoDraft(state.draft.size)
    drawPhoto(photo, PhotoEdit.NONE, whole, Placement.of(whole.crop, state.room), Swing())
}

/** All of the [photo], as the [draft] turns it, and over its crop the [vignette] in [colour]. */
internal fun DrawScope.drawEdit(
    draft: PhotoDraft,
    colour: Colour,
    placement: Placement,
    swing: Swing,
    photo: Shown,
    vignette: VignetteLayer?,
) {
    drawPhoto(photo, draft.edit, draft, placement, swing)
    vignette?.run { drawVignette(colour, placement.rectOf(draft.crop), swing) }
}

private fun DrawScope.drawPhoto(
    photo: Shown,
    edit: PhotoEdit,
    draft: PhotoDraft,
    placement: Placement,
    swing: Swing,
) {
    val matrix = matrixOf(edit, draft, placement)
    val middle = placement.rectOf(draft.crop).center
    matrix.postRotate(swing.degrees, middle.x, middle.y)
    matrix.postScale(swing.scale * swing.scaleX, swing.scale, middle.x, middle.y)
    photo.drawOn(drawContext.canvas.nativeCanvas, matrix, draft.size, placement.scale)
}

/** Leads from the pixels of the photo of a [draft] to where a [placement] shows them with an [edit]. */
internal fun matrixOf(
    edit: PhotoEdit,
    draft: PhotoDraft,
    placement: Placement,
): Matrix {
    val matrix = edit.projection(draft.size).toMatrix()
    matrix.postScale(placement.scale, placement.scale)
    matrix.postTranslate(placement.origin.x, placement.origin.y)
    return matrix
}
