package elea.android.ui.photos.edit

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.unit.dp

/** How long a finger has to lie still, in milliseconds. One that begins to swipe slowly does not. */
internal const val HOLD = 250L

/** What part of the way to a swipe is still lying still. */
private const val STILL = 0.25f

/** A second finger this soon after the first began to move was to land with it, in milliseconds. */
internal const val TOGETHER = 300L

/** How close together two taps are one double tap. */
private val DoubleTapReach = 48.dp

/** What one finger does on the photo from where it begins to move. */
internal interface Stroke {
    fun begin(at: Offset)

    /** Unless it [is sure][isSure], a second finger may still show that this was no stroke. */
    fun move(
        to: Offset,
        isSure: Boolean,
    )

    fun end()

    /** Leaves everything as it was before it began. */
    fun cancel()
}

/** What fingers do to the photo, everywhere the same. */
internal interface Touches {
    /** What one finger that landed [at] a point does from here on; null if it has nothing to do. */
    fun stroke(at: Offset): Stroke?

    /** Has a finger tapped [at] a point, and says whether that did something. Otherwise two of them are a double tap. */
    fun tap(at: Offset): Boolean = false

    /** Whether a finger lies still. */
    fun hold(isHeld: Boolean)

    /** Two fingers around [centre] went on by [distance] and are [factor] times as far apart. */
    fun pinch(
        centre: Offset,
        distance: Offset,
        factor: Float,
    )
}

/** Makes out what fingers want on the photo, the first of them [at] a point and a [time] in milliseconds. */
internal class Fingers(
    private val touches: Touches,
    private val at: Offset,
    time: Long,
    private val slop: Float,
) {
    private enum class Meaning {
        /** Nothing yet, and a tap if nothing comes. */
        OPEN,
        STROKE,
        HOLD,

        /** Moves and zooms the photo, until all fingers are gone. */
        PINCH,
    }

    private var meaning = Meaning.OPEN
    private var stroke: Stroke? = null
    private var rest = at
    private var restsSince = time
    private var strokesSince = time

    /** Whether they have done nothing so far. */
    val isOpen: Boolean get() = meaning == Meaning.OPEN

    /** How much longer the finger has to lie still at the time [now]. */
    fun patience(now: Long): Long = (restsSince + HOLD - now).coerceAtLeast(0)

    /** The finger has lain still for so long. */
    fun hold() {
        meaning = Meaning.HOLD
        touches.hold(true)
    }

    /** So [many] fingers are on the photo [now], and the first one is at [to]. */
    fun move(
        to: Offset,
        many: Int,
        now: Long,
    ) {
        if (many > 1 && meaning != Meaning.PINCH) {
            leave(isLost = meaning == Meaning.STROKE && !isSure(now))
            meaning = Meaning.PINCH
        } else if (isOpen && (to - at).getDistance() > slop) {
            meaning = Meaning.STROKE
            strokesSince = now
            stroke = touches.stroke(at)?.also { it.begin(to) }
        } else if (isOpen && (to - rest).getDistance() > slop * STILL) {
            rest = to
            restsSince = now
        }
        stroke?.move(to, isSure(now))
    }

    /** Ends what they do, as if it had never begun if that [is lost][isLost]. */
    fun leave(isLost: Boolean) {
        if (meaning == Meaning.HOLD) touches.hold(false)
        stroke?.run { if (isLost) cancel() else end() }
        stroke = null
    }

    private fun isSure(now: Long) = now - strokesSince >= TOGETHER
}

/** Tells [touches] what fingers mean, [onTouch] of each first one that lands, and [onDoubleTap] where one tapped twice. */
internal suspend fun PointerInputScope.detectTouches(
    touches: Touches,
    onTouch: () -> Unit,
    onDoubleTap: (Offset) -> Unit,
) {
    var tapped: PointerInputChange? = null
    awaitEachGesture {
        val down = awaitFirstDown()
        down.consume()
        onTouch()
        val isTap = follow(down, touches)
        if (isTap && touches.tap(down.position)) return@awaitEachGesture
        val isSecond =
            tapped?.let {
                down.uptimeMillis - it.uptimeMillis < viewConfiguration.doubleTapTimeoutMillis + HOLD &&
                    (down.position - it.position).getDistance() < DoubleTapReach.toPx()
            } == true
        if (isTap && isSecond) onDoubleTap(down.position)
        tapped = down.takeIf { isTap && !isSecond }
    }
}

/** Until no finger is left; says whether it was a tap. */
private suspend fun AwaitPointerEventScope.follow(
    down: PointerInputChange,
    touches: Touches,
): Boolean {
    val fingers = Fingers(touches, down.position, down.uptimeMillis, viewConfiguration.touchSlop)
    var now = down.uptimeMillis
    var at = down.position
    var isLost = false
    try {
        while (true) {
            val event = awaitNext(fingers, now)
            if (event == null) {
                fingers.hold()
                continue
            }
            val pressed = event.changes.count { it.pressed }
            if (pressed == 0) {
                // The system takes fingers away that are on their way back, and Compose says so by using them up.
                isLost = event.changes.any { it.isConsumed }
                event.changes.forEach { it.consume() }
                return fingers.isOpen && !isLost
            }
            now = event.changes.first().uptimeMillis
            at = event.changes.firstOrNull { it.id == down.id && it.pressed }?.position ?: at
            fingers.move(at, pressed, now)
            if (event.changes.count { it.pressed && it.previousPressed } > 1) {
                val centre = event.calculateCentroid(useCurrent = false)
                if (centre.isSpecified) touches.pinch(centre, event.calculatePan(), event.calculateZoom())
            }
            event.changes.forEach { it.consume() }
        }
    } finally {
        fingers.leave(isLost)
    }
}

/** Null once the finger has lain still for so long that it holds the photo. */
private suspend fun AwaitPointerEventScope.awaitNext(
    fingers: Fingers,
    now: Long,
): PointerEvent? =
    if (fingers.isOpen) {
        withTimeoutOrNull(fingers.patience(now)) { awaitPointerEvent() }
    } else {
        awaitPointerEvent()
    }
