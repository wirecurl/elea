package elea.android.ui.photos.edit

import androidx.compose.runtime.Immutable
import androidx.compose.ui.geometry.Offset
import elea.core.Mask
import elea.core.PhotoDraft
import elea.core.Place
import elea.core.Projection
import elea.engine.MaskGrip
import elea.engine.MaskOutline
import elea.engine.edgeTowards
import kotlin.math.max

/** Leads from the frame of a [draft], which has its photo at a [placement] of the screen, to there, and back. */
internal class StageMap(
    draft: PhotoDraft,
    private val placement: Placement,
) {
    private val long = draft.size.run { max(width, height) }.toDouble()
    private val source = draft.edit.source(draft.size)
    private val way = draft.edit.projection(draft.size)

    private fun Offset.inFrame(): Pair<Double, Double> =
        ((this - placement.origin) / placement.scale).let { it.x.toDouble() to it.y.toDouble() }

    /** The place of the photo that shows at a [point]. */
    fun placeAt(point: Offset): Place = point.inFrame().let { (x, y) -> source.placeAt(x, y, long) }

    /** How many pixels of the screen its longer side would have if it were as large everywhere as at a [point]. */
    fun longAt(point: Offset): Double {
        val (x, y) = point.inFrame()
        return long * placement.scale / source.enlargement(x, y)
    }

    /** Where a [place] of the photo shows. */
    fun pointOf(place: Place): Offset =
        way.point(place.x * long, place.y * long).let { (x, y) -> onScreen(Place(x, y)) }

    /** Where a [point] of the frame is, in pixels of the photo. */
    fun onScreen(point: Place): Offset =
        Offset(point.x.toFloat(), point.y.toFloat()) * placement.scale + placement.origin
}

/** The place of a photo, whose longer side is so [long], at a point of what this leads from. */
private fun Projection.placeAt(
    x: Double,
    y: Double,
    long: Double,
): Place = point(x, y).let { (across, down) -> Place(across / long, down / long) }

/** The place of the photo that shows at a point of the frame. */
internal fun PhotoDraft.placeAt(
    x: Double,
    y: Double,
): Place = edit.source(size).placeAt(x, y, max(size.width, size.height).toDouble())

/** How far from a handle and from a line a finger takes hold of it, and from a circle the handle is that turns it. */
@Immutable
internal class MaskReach(
    val handle: Float,
    val line: Float,
    val gap: Float,
)

/** An [outline] on the screen. */
internal class MaskShape(
    outline: MaskOutline,
    map: StageMap,
    gap: Float,
) {
    /** A [grip] that a finger holds, which is [at] this point. */
    class Held(
        val grip: MaskGrip,
        val at: Offset,
    )

    val lines: List<Pair<Offset, Offset>> = outline.lines.map { (from, to) -> map.onScreen(from) to map.onScreen(to) }
    val edges: List<List<Offset>> = outline.edges.map { it.map(map::onScreen) }
    private val grips = outline.grips.map { (grip, point) -> Held(grip, map.onScreen(point)) }

    /** The top of a circle, from which a line leads to the handle that turns it. */
    val top: Offset? = grips.firstOrNull { it.grip == MaskGrip.TOP }?.at
    val handles: List<Held> =
        grips.map { if (it.grip == MaskGrip.TOP) Held(it.grip, further(it.at, gap)) else it }

    private fun further(
        top: Offset,
        gap: Float,
    ): Offset {
        val way = top - grips.first().at
        return top + way * (gap / way.getDistance().coerceAtLeast(1f))
    }

    /** What of the [mask] a finger takes hold of [at] a point: the closest handle, or else a line. */
    fun heldAt(
        at: Offset,
        mask: Mask,
        map: StageMap,
        reach: MaskReach,
    ): Held? {
        val handle = handles.minBy { (it.at - at).getDistance() }
        if ((handle.at - at).getDistance() <= reach.handle) return handle
        val line = lines.indices.minByOrNull { distance(at, lines[it]) }
        if (line != null && distance(at, lines[line]) <= reach.line) return grips[line]
        val edge = edges.firstOrNull() ?: return null
        val isNear = edge.indices.any { distance(at, edge[it] to edge[(it + 1) % edge.size]) <= reach.line }
        return if (isNear) Held(MaskGrip.EDGE, map.pointOf(mask.edgeTowards(map.placeAt(at)))) else null
    }
}

/** How far a [point] is from the [line] between two others. */
private fun distance(
    point: Offset,
    line: Pair<Offset, Offset>,
): Float {
    val (from, to) = line
    val (way, there) = to - from to point - from
    val part = (there.x * way.x + there.y * way.y) / way.getDistanceSquared().coerceAtLeast(1e-6f)
    return (there - way * part.coerceIn(0f, 1f)).getDistance()
}
