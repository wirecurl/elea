package elea.android.ui.photos.edit

import android.graphics.Bitmap
import android.graphics.Paint
import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import elea.android.R
import elea.android.ui.photos.Labels
import elea.android.ui.theme.EleaTheme
import elea.core.Mask
import elea.core.Place
import elea.engine.MaskGrip
import elea.engine.dragged
import elea.engine.turned
import kotlin.math.max
import kotlin.math.roundToInt

private val HandleReach = 28.dp
private val LineReach = 20.dp
private val TurnGap = 32.dp

/** What a screen reader finds a handle by. */
private val Target = 48.dp

/** How much of the longer side of the photo one action of a screen reader moves a handle by, and turns a circle by. */
private const val MOVE = 0.05
private const val TURN = 15.0

@Composable
internal fun rememberMaskReach(): MaskReach {
    val density = LocalDensity.current
    return remember(density) { density.run { MaskReach(HandleReach.toPx(), LineReach.toPx(), TurnGap.toPx()) } }
}

/** Shows over the photo of a [PhotoStage] where the chosen mask is and what of it a finger can drag. */
@Composable
internal fun MaskStage(
    state: EditorState,
    tool: MaskTool,
    darkroom: Darkroom,
    zoom: StageZoom,
    labels: Labels,
    modifier: Modifier = Modifier,
) {
    DisposableEffect(tool) {
        tool.isOpen = true
        onDispose { tool.isOpen = false }
    }
    val changesColour = state.isMoving && !tool.reshapes
    LaunchedEffect(changesColour) { if (changesColour) tool.showArea(false) }
    val colours = EleaTheme.colors
    val gap = rememberMaskReach().gap
    val paint = remember { Paint(Paint.FILTER_BITMAP_FLAG) }
    Box(modifier.clipToBounds()) {
        Canvas(Modifier.fillMaxSize()) {
            if (state.compares || state.room.isEmpty) return@Canvas
            val placement = zoom.placementOf(state)
            val map = StageMap(state.draft, placement)
            val crop = placement.rectOf(state.draft.crop)
            val pen = Pen(colours.mark, colours.markEdge)
            clipRect(crop.left, crop.top, crop.right, crop.bottom) {
                darkroom.area?.takeIf { tool.area != null }?.let { area ->
                    paint.color = colours.masked.toArgb()
                    drawArea(area, state, placement, paint)
                }
            }
            if (!changesColour && !tool.paints) {
                tool.shapeOn(map, gap)?.let { shape ->
                    clipRect(crop.left, crop.top, crop.right, crop.bottom) { drawLines(shape, pen) }
                    shape.handles.forEach { drawHandle(it.at, if (it.grip == MaskGrip.WHOLE) 9.dp else 6.dp, pen) }
                }
            }
            val softness = tool.brush.softness
            tool.stroke?.finger?.let { drawRing(it.at, it.radius, softness, pen) }
            if (tool.isSizing) {
                val long = map.longAt(crop.center)
                drawRing(crop.center, (tool.brush.radiusOn(long) * long).toFloat(), softness, pen)
            }
        }
        if (!tool.paints) tool.mask?.let { HandlesForReaders(state, tool, it, zoom, gap, labels) }
    }
}

private fun DrawScope.drawArea(
    area: Bitmap,
    state: EditorState,
    placement: Placement,
    paint: Paint,
) {
    val draft = state.draft
    val lie = Lie.whole(area.width, area.height).placed(matrixOf(draft.edit, draft, placement), draft.size)
    drawContext.canvas.nativeCanvas.drawBitmap(area, lie, paint)
}

/** Draws what shows on any ground: a thin line in [colour] on a wider one, its [edge]. */
private class Pen(
    val colour: Color,
    val edge: Color,
)

private fun DrawScope.drawLine(
    path: Path,
    isDashed: Boolean,
    pen: Pen,
) {
    val dashes = if (isDashed) PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 5.dp.toPx())) else null
    drawPath(path, pen.edge, style = Stroke(3.dp.toPx()))
    drawPath(path, pen.colour, style = Stroke(1.5.dp.toPx(), pathEffect = dashes))
}

private fun lineThrough(
    points: List<Offset>,
    isClosed: Boolean = false,
) = Path().apply {
    points.forEachIndexed { index, (x, y) -> if (index == 0) moveTo(x, y) else lineTo(x, y) }
    if (isClosed) close()
}

/** What fades does so between dashed lines. */
private fun DrawScope.drawLines(
    shape: MaskShape,
    pen: Pen,
) {
    shape.lines.forEachIndexed { index, (from, to) -> drawLine(lineThrough(listOf(from, to)), index > 0, pen) }
    shape.edges.forEachIndexed { index, edge -> drawLine(lineThrough(edge, isClosed = true), index > 0, pen) }
    shape.top?.let { drawLine(lineThrough(listOf(it, shape.handles.last().at)), isDashed = false, pen) }
}

private fun DrawScope.drawHandle(
    at: Offset,
    radius: Dp,
    pen: Pen,
) {
    drawCircle(pen.edge, (radius + 1.dp).toPx(), at)
    drawCircle(pen.colour, radius.toPx(), at)
}

/** How large a brush is, and up to where it paints in full. */
private fun DrawScope.drawRing(
    at: Offset,
    radius: Float,
    softness: Double,
    pen: Pen,
) {
    for ((colour, width) in listOf(pen.edge to 3.dp, pen.colour to 1.5.dp)) {
        drawCircle(colour, radius, at, style = Stroke(width.toPx()))
    }
    val dashes = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))
    val whole = radius * (1 - softness / 100).toFloat()
    if (whole > 0 && softness > 0) drawCircle(pen.colour, whole, at, style = Stroke(1.dp.toPx(), pathEffect = dashes))
}

private val WAYS =
    listOf(
        R.string.move_left to Offset(-1f, 0f),
        R.string.move_right to Offset(1f, 0f),
        R.string.move_up to Offset(0f, -1f),
        R.string.move_down to Offset(0f, 1f),
    )

/** The handles of the [mask] for a screen reader, which moves them by its actions. */
@Composable
private fun HandlesForReaders(
    state: EditorState,
    tool: MaskTool,
    mask: Mask,
    zoom: StageZoom,
    gap: Float,
    labels: Labels,
) {
    val grips = tool.outline?.grips ?: return
    val frame = state.draft.frame

    fun percent(part: Double) = labels.number((part * 100).roundToInt())
    grips.forEachIndexed { index, (grip, at) ->
        val name = stringResource(grip.label(isFirst = index == grips.indexOfFirst { it.first == grip }))
        val told =
            when (grip) {
                MaskGrip.TOP -> {
                    stringResource(R.string.edit_degrees, labels.degrees(mask.circle?.angle ?: 0.0))
                }

                else -> {
                    stringResource(
                        R.string.edit_mask_place,
                        percent(at.x / frame.width),
                        percent(at.y / frame.height),
                    )
                }
            }
        val actions =
            if (grip == MaskGrip.TOP) {
                listOf(R.string.action_turn_left to -TURN, R.string.action_turn_right to TURN)
                    .map { (text, degrees) -> stringResource(text) to { mask.turned(degrees) } }
            } else {
                WAYS.map { (text, way) ->
                    stringResource(text) to {
                        val step = MOVE * max(frame.width, frame.height)
                        mask.dragged(grip, state.draft.placeAt(at.x + way.x * step, at.y + way.y * step))
                    }
                }
            }
        Box(
            Modifier
                .offset {
                    val map = StageMap(state.draft, zoom.placementOf(state))
                    val point =
                        tool
                            .shapeOn(map, gap)
                            ?.handles
                            ?.getOrNull(index)
                            ?.at ?: Offset.Zero
                    val half = Target.toPx() / 2
                    IntOffset((point.x - half).roundToInt(), (point.y - half).roundToInt())
                }.size(Target)
                .semantics {
                    contentDescription = name
                    stateDescription = told
                    customActions =
                        actions.map { (text, change) ->
                            CustomAccessibilityAction(text) {
                                state.change(tool.with(change()))
                                true
                            }
                        }
                },
        )
    }
}

/** A circle has two handles for its width, the left one first. */
@StringRes
private fun MaskGrip.label(isFirst: Boolean): Int =
    when (this) {
        MaskGrip.WHOLE, MaskGrip.EDGE -> R.string.edit_mask_move
        MaskGrip.FROM -> R.string.edit_mask_from
        MaskGrip.TO -> R.string.edit_mask_to
        MaskGrip.WIDTH -> if (isFirst) R.string.edit_mask_left else R.string.edit_mask_right
        MaskGrip.HEIGHT -> R.string.edit_mask_bottom
        MaskGrip.TOP -> R.string.edit_mask_turn
    }
