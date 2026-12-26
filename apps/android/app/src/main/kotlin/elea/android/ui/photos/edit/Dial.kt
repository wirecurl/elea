package elea.android.ui.photos.edit

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.res.stringResource
import elea.android.ui.photos.Labels
import elea.engine.Adjustable
import kotlin.math.abs

/** An [amount] of the edit with its [name], for a slider or a swipe. [change] is what the edit is with another one. */
@Immutable
internal class Dial(
    val name: String,
    val amount: Amount,
    val change: (Double) -> Step,
)

@Composable
internal fun dialOf(
    state: EditorState,
    setting: Adjustable,
    labels: Labels,
): Dial {
    val value = state.colour[setting]
    return Dial(
        stringResource(setting.label),
        Amount(value, labels.amount(setting, value), setting.range, setting.step, setting.neutral, setting.mark),
    ) { state.now.copy(colour = state.colour.with(setting, it)) }
}

/** How far a finger may stray up or down from where it began, in dp, before it changes less than the whole. */
private const val STRAY = 48f

/** How much further away it changes half of that, two times as far a third and so on, and the least. */
private const val HALF = 64f
private const val FINEST = 0.125f

/** What part of its way a finger changes something by that is so [far] above or below where it began, in dp. */
internal fun finenessAt(far: Float): Float = (1 / (1 + (far - STRAY).coerceAtLeast(0f) / HALF)).coerceAtLeast(FINEST)

/**
 * Turns a [dial] of [state] by the way a finger goes to the side: from one of its ends to the other by [width] pixels,
 * and in finer steps the further it goes up or down meanwhile. All of it is one step of the edit.
 */
internal class DialStroke(
    private val state: EditorState,
    private val dial: Dial,
    private val width: Float,
    private val density: Float,
    private val onTurn: (Boolean) -> Unit,
    private val onTick: (HapticFeedbackType) -> Unit,
) : Stroke {
    private val before = state.trail
    private val range = dial.amount.range
    private var from = Offset.Zero
    private var last = 0f

    /** Between the steps of the dial, of which it last showed [value]. */
    private var place = dial.amount.value
    private var value = place

    override fun begin(at: Offset) {
        from = at
        last = at.x
        state.begin()
        onTurn(true)
    }

    override fun move(
        to: Offset,
        isSure: Boolean,
    ) {
        // Another finger can undo what it turns meanwhile.
        if (!state.isMoving) return
        val part = (to.x - last) / width * finenessAt(abs(to.y - from.y) / density)
        last = to.x
        place = (place + part * (range.endInclusive - range.start)).coerceIn(range)
        val next = dial.amount.stepAt(place.toFloat())
        if (next == value) return
        val tick = dial.amount.marks.tick(value, next)
        if (isSure && tick != null) onTick(tick)
        value = next
        state.show(dial.change(next))
    }

    override fun end() {
        state.end()
        onTurn(false)
    }

    override fun cancel() {
        state.takeBack(before)
        onTurn(false)
    }
}
