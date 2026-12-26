package elea.android.ui.photos.edit

import android.content.res.Resources
import androidx.annotation.StringRes
import elea.android.R
import elea.android.ui.photos.Labels
import elea.core.MaskKind
import elea.core.Tilt
import elea.engine.MaskName
import elea.engine.Phrase
import elea.engine.StyleWords
import elea.engine.Words
import kotlin.math.roundToInt

/** What a change did, such as "Contrast +20, Cropped to 4:3 and 2 more". */
internal fun Words.told(
    resources: Resources,
    labels: Labels,
): String {
    val said = phrases.joinToString { it.told(resources, labels) }
    return if (more == 0) said else resources.getString(R.string.history_more, said, labels.number(more))
}

private fun Phrase.told(
    resources: Resources,
    labels: Labels,
): String =
    when (this) {
        Phrase.Unchanged -> resources.getString(R.string.history_nothing)
        Phrase.Unknown -> resources.getString(R.string.history_unknown)
        Phrase.Reset -> resources.getString(R.string.history_reset)
        Phrase.Undone -> resources.getString(R.string.history_undone)
        Phrase.TakenOver -> resources.getString(R.string.history_taken_over)
        is Phrase.Copied -> copied(style, resources, labels)
        is Phrase.Back -> resources.getString(R.string.history_back, labels.momentHere(moment * 1000))
        Phrase.Mirrored -> resources.getString(R.string.history_mirrored)
        Phrase.Turned -> resources.getString(R.string.history_turned)
        is Phrase.Straightened -> straightened(degrees, resources, labels)
        Phrase.StraightenedNot -> resources.getString(R.string.history_straightened_not)
        is Phrase.InPerspective -> inPerspective(this, resources, labels)
        Phrase.PerspectiveNot -> resources.getString(R.string.history_perspective_not)
        Phrase.Cropped -> resources.getString(R.string.history_cropped)
        is Phrase.CroppedTo -> resources.getString(R.string.history_cropped_to, "$width:$height")
        Phrase.CroppedNot -> resources.getString(R.string.history_cropped_not)
        is Phrase.Styled -> style.told(resources, labels)
        is Phrase.Preset -> resources.getString(R.string.history_preset, name)
        Phrase.StyleRemoved -> resources.getString(R.string.history_look_not)
        is Phrase.Amount -> "${resources.getString(setting.label)} ${labels.amount(setting, value)}"
        Phrase.Curve -> resources.getString(R.string.edit_curve)
        Phrase.Ranges -> resources.getString(R.string.edit_ranges)
        Phrase.Grading -> resources.getString(R.string.edit_grading)
        is Phrase.MaskAdded -> resources.getString(R.string.history_mask_added, mask.told(resources, labels))
        is Phrase.MaskRemoved -> resources.getString(R.string.history_mask_removed, mask.told(resources, labels))
        is Phrase.MaskChanged -> resources.getString(R.string.history_mask_changed, mask.told(resources, labels))
        is Phrase.MaskAmount -> amountOf(this, resources, labels)
    }

internal val MaskKind.label: Int
    @StringRes
    get() =
        when (this) {
            MaskKind.GRADIENT -> R.string.edit_mask_gradient
            MaskKind.CIRCLE -> R.string.edit_mask_circle
            MaskKind.BRUSH -> R.string.edit_mask_brush
        }

private fun MaskName.told(
    resources: Resources,
    labels: Labels,
) = resources.getString(R.string.edit_mask_name, resources.getString(kind.label), labels.number(number))

private fun amountOf(
    now: Phrase.MaskAmount,
    resources: Resources,
    labels: Labels,
) = resources.getString(
    R.string.history_mask_amount,
    now.mask.told(resources, labels),
    resources.getString(now.setting.label),
    labels.amount(now.setting, now.value),
)

private fun copied(
    style: StyleWords?,
    resources: Resources,
    labels: Labels,
) = style?.let { resources.getString(R.string.history_copied_style, it.told(resources, labels)) }
    ?: resources.getString(R.string.history_copied)

private fun straightened(
    degrees: Double,
    resources: Resources,
    labels: Labels,
) = resources.getString(
    R.string.history_straightened,
    resources.getString(R.string.edit_degrees, labels.degrees(degrees)),
)

private fun inPerspective(
    now: Phrase.InPerspective,
    resources: Resources,
    labels: Labels,
) = listOf(Tilt.VERTICAL to now.vertical, Tilt.HORIZONTAL to now.horizontal)
    .filter { (_, value) -> value != 0.0 }
    .joinToString(" / ") { (way, value) -> "${resources.getString(way.label)} ${labels.signed(value.roundToInt())}" }
    .let { resources.getString(R.string.history_perspective, it) }

private fun StyleWords.told(
    resources: Resources,
    labels: Labels,
): String {
    val (preset, look) = preset to look
    val name =
        when {
            isCorrection -> resources.getString(R.string.look_auto)
            preset != null -> resources.getString(R.string.history_preset, preset)
            look == null -> resources.getString(R.string.history_preset_unnamed)
            isImported -> resources.getString(R.string.history_look, look)
            else -> resources.getString(R.string.history_look, lookName(look, resources))
        }
    return listOfNotNull(
        name,
        if (strength < 100) resources.getString(R.string.edit_percent, labels.number(strength.roundToInt())) else null,
        if (isExact) resources.getString(R.string.history_unfitted) else null,
    ).joinToString()
}
