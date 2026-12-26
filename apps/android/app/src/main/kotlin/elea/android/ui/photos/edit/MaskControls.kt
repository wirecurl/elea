package elea.android.ui.photos.edit

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import elea.android.R
import elea.android.ui.components.EleaIcon
import elea.android.ui.components.IconAction
import elea.android.ui.components.IconSwitch
import elea.android.ui.photos.Labels
import elea.android.ui.theme.EleaTheme
import elea.core.BrightnessRange
import elea.core.MOST_MASKS
import elea.core.Mask
import elea.core.MaskKind
import elea.engine.Brush
import elea.engine.MaskName
import elea.engine.get
import elea.engine.with
import kotlin.math.roundToInt

/** What brightness and percentages are between. */
private val PERCENT = 0.0..100.0

/** How softly a circle fades and a brush paints at first. */
private const val SOFT = 50.0

private val MaskKind.icon: Int
    @DrawableRes
    get() =
        when (this) {
            MaskKind.GRADIENT -> R.drawable.lucide_square_axis_horizontal
            MaskKind.CIRCLE -> R.drawable.lucide_circle_dashed
            MaskKind.BRUSH -> R.drawable.lucide_brush
        }

@Composable
private fun MaskName.told(labels: Labels) =
    stringResource(R.string.edit_mask_name, stringResource(kind.label), labels.number(number))

private val MaskPart.label: Int
    @StringRes
    get() =
        when (this) {
            MaskPart.BRIGHTNESS -> R.string.edit_mask_brightness
            MaskPart.FEATHER -> R.string.edit_mask_feather
            else -> checkNotNull(setting).label
        }

/** What a [mask] has of this; empty for what changes nothing. */
@Composable
private fun MaskPart.toldOf(
    mask: Mask,
    labels: Labels,
): String {
    val setting = setting
    return when {
        this == MaskPart.BRIGHTNESS -> {
            mask.brightness?.told(labels).orEmpty()
        }

        setting == null -> {
            mask.circle
                ?.feather
                ?.takeIf { it != SOFT }
                ?.let { labels.number(it.roundToInt()) }
                .orEmpty()
        }

        mask[setting] == 0.0 -> {
            ""
        }

        else -> {
            labels.amount(setting, mask[setting])
        }
    }
}

@Composable
private fun BrightnessRange.told(labels: Labels) =
    stringResource(R.string.edit_mask_range, labels.number(low.roundToInt()), labels.number(high.roundToInt()))

/** What a swipe over the photo changes of the chosen mask; null for nothing, and while a finger paints. */
@Composable
internal fun dialOf(
    tool: MaskTool,
    labels: Labels,
): Dial? = if (tool.paints) null else tool.mask?.let { dialOf(tool, it, tool.part, labels) }

/** Null for what is no single number. */
@Composable
private fun dialOf(
    tool: MaskTool,
    mask: Mask,
    part: MaskPart,
    labels: Labels,
): Dial? {
    val (setting, circle) = part.setting to mask.circle
    val name = stringResource(part.label)
    return when {
        setting != null -> {
            val value = mask[setting]
            val amount = Amount(value, labels.amount(setting, value), setting.range, setting.step, mark = setting.mark)
            Dial(name, amount) { tool.with(mask.with(setting, it)) }
        }

        part == MaskPart.FEATHER && circle != null -> {
            val amount = Amount(circle.feather, labels.number(circle.feather.roundToInt()), PERCENT, 1.0, SOFT)
            Dial(name, amount) { tool.with(mask.copy(circle = circle.copy(feather = it))) }
        }

        else -> {
            null
        }
    }
}

/** The masks of a photo, and what the chosen one of them changes. */
@Composable
internal fun MaskControls(
    state: EditorState,
    tool: MaskTool,
    labels: Labels,
    space: ToolSpace,
    modifier: Modifier = Modifier,
) {
    val mask = tool.mask
    if (space == ToolSpace.BESIDE || space == ToolSpace.NARROW) {
        Column(modifier.verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            if (space == ToolSpace.NARROW) {
                MaskChips(tool, labels)
                Row(Modifier.align(Alignment.End).padding(horizontal = 4.dp)) { MaskActions(tool, labels) }
            } else {
                MaskRow(tool, labels)
            }
            when {
                tool.paints -> BrushControls(tool, labels, isInLine = space == ToolSpace.BESIDE && fitsInLine())
                mask == null -> About()
                space == ToolSpace.NARROW -> PartList(state, tool, mask, labels)
                else -> PartSliders(state, tool, mask, labels)
            }
        }
        return
    }
    val isInLine = space == ToolSpace.LOW && fitsInLine()
    Column(modifier, Arrangement.spacedBy(if (space == ToolSpace.LOW) 0.dp else 8.dp)) {
        // What is chosen among stays in sight, however large the text makes the controls.
        Box(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            when {
                tool.paints -> BrushControls(tool, labels, fitsInLine())
                mask == null -> About()
                else -> PartSlider(state, tool, mask, tool.part, labels, Modifier.padding(horizontal = 24.dp), isInLine)
            }
        }
        if (mask != null && !tool.paints) PartChips(tool, mask, labels)
        MaskRow(tool, labels)
    }
}

@Composable
private fun About() =
    Text(
        stringResource(R.string.edit_masks_about),
        Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )

@Composable
private fun MaskRow(
    tool: MaskTool,
    labels: Labels,
) = Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    MaskChips(tool, labels, Modifier.weight(1f))
    MaskActions(tool, labels)
}

/** Among them the chosen one stays in sight, whatever room the icons beside them leave. */
@Composable
private fun MaskChips(
    tool: MaskTool,
    labels: Labels,
    modifier: Modifier = Modifier,
) {
    var room by remember { mutableIntStateOf(0) }
    Row(
        modifier
            .onSizeChanged { room = it.width }
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 12.dp)
            .selectableGroup(),
    ) {
        tool.names.forEachIndexed { index, name ->
            val isChosen = index == tool.index
            val place = remember { BringIntoViewRequester() }
            LaunchedEffect(isChosen, room) { if (isChosen) place.bringIntoView() }
            val apart = Modifier.bringIntoViewRequester(place).padding(horizontal = 4.dp)
            IconChip(name.told(labels), name.kind.icon, isChosen, apart) { tool.choose(index) }
        }
    }
}

@Composable
private fun IconChip(
    text: String,
    @DrawableRes icon: Int,
    isChosen: Boolean,
    modifier: Modifier = Modifier,
    onChoose: () -> Unit,
) = FilterChip(
    isChosen,
    onChoose,
    { Text(text, maxLines = 1) },
    modifier,
    leadingIcon = { EleaIcon(icon, null, size = FilterChipDefaults.IconSize) },
    // As its text, for blue would look chosen.
    colors = FilterChipDefaults.filterChipColors(iconColor = MaterialTheme.colorScheme.onSurfaceVariant),
)

@Composable
private fun RowScope.MaskActions(
    tool: MaskTool,
    labels: Labels,
) {
    val mask = tool.mask
    if (mask != null) {
        IconSwitch(R.drawable.lucide_eye, stringResource(R.string.edit_mask_area), tool.showsArea) { tool.showArea(it) }
        IconSwitch(R.drawable.lucide_brush, stringResource(R.string.edit_brush), tool.paints) { tool.paint(it) }
        MoreOfMask(tool, mask)
    }
    AddMask(tool, labels)
}

@Composable
private fun AddMask(
    tool: MaskTool,
    labels: Labels,
) {
    var isOpen by remember { mutableStateOf(false) }
    Box {
        val name =
            if (tool.canAdd) {
                stringResource(R.string.edit_mask_add)
            } else {
                stringResource(R.string.edit_masks_most, labels.number(MOST_MASKS))
            }
        IconAction(R.drawable.lucide_plus, name, enabled = tool.canAdd) { isOpen = true }
        DropdownMenu(isOpen, onDismissRequest = { isOpen = false }) {
            MaskKind.entries.forEach { kind ->
                Entry(stringResource(kind.label), kind.icon) {
                    isOpen = false
                    if (kind == MaskKind.BRUSH) tool.beginBrush() else tool.add(kind)
                }
            }
        }
    }
}

@Composable
private fun MoreOfMask(
    tool: MaskTool,
    mask: Mask,
) {
    var isOpen by remember { mutableStateOf(false) }
    Box {
        IconAction(R.drawable.lucide_ellipsis_vertical, stringResource(R.string.more_actions)) { isOpen = true }
        DropdownMenu(isOpen, onDismissRequest = { isOpen = false }) {
            val invert = R.string.edit_mask_invert
            Entry(stringResource(invert), R.drawable.lucide_contrast, isOn = mask.inverted) {
                isOpen = false
                tool.invert()
            }
            Entry(stringResource(R.string.edit_mask_duplicate), R.drawable.lucide_copy, enabled = tool.canAdd) {
                isOpen = false
                tool.duplicate()
            }
            Entry(stringResource(R.string.edit_mask_delete), R.drawable.lucide_trash) {
                isOpen = false
                tool.delete()
            }
        }
    }
}

/** An entry of a menu, with a tick where it [is on][isOn]. */
@Composable
private fun Entry(
    text: String,
    @DrawableRes icon: Int,
    enabled: Boolean = true,
    isOn: Boolean? = null,
    onClick: () -> Unit,
) = DropdownMenuItem(
    text = { Text(text) },
    onClick = onClick,
    if (isOn == null) Modifier else Modifier.semantics { selected = isOn },
    leadingIcon = { EleaIcon(icon, null, size = 20.dp) },
    trailingIcon = { if (isOn == true) EleaIcon(R.drawable.lucide_check, null, size = 20.dp) },
    enabled = enabled,
)

/** Which part of the [mask] the slider changes. */
@Composable
private fun PartChips(
    tool: MaskTool,
    mask: Mask,
    labels: Labels,
) = Row(
    Modifier
        .fillMaxWidth()
        .horizontalScroll(rememberScrollState())
        .padding(horizontal = 16.dp)
        .selectableGroup(),
    Arrangement.spacedBy(8.dp),
) {
    tool.parts.forEach { part ->
        val isChosen = part == tool.part
        // That of the chosen one stands above the slider, and here would move the others while it changes.
        val told = if (isChosen) "" else part.toldOf(mask, labels)
        FilterChip(
            selected = isChosen,
            onClick = { tool.choose(part) },
            label = { Text("${stringResource(part.label)} $told".trim(), maxLines = 1) },
        )
    }
}

/** A slider for each part of the [mask]. Touched, it is chosen. */
@Composable
private fun PartSliders(
    state: EditorState,
    tool: MaskTool,
    mask: Mask,
    labels: Labels,
) = Column(Modifier.padding(horizontal = 16.dp)) {
    val isInLine = fitsInLine()
    tool.parts.forEach { part ->
        val touched =
            Modifier.pointerInput(tool, part) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial)
                    tool.choose(part)
                }
            }
        PartSlider(state, tool, mask, part, labels, touched, isInLine, isChosen = part == tool.part)
    }
}

/** The parts of the [mask] with their values, below each other in little width, and the slider of the chosen one. */
@Composable
private fun PartList(
    state: EditorState,
    tool: MaskTool,
    mask: Mask,
    labels: Labels,
) = Column(Modifier.padding(4.dp).selectableGroup()) {
    tool.parts.forEach { part ->
        if (part == tool.part) {
            val shown =
                Modifier
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.secondaryContainer)
                    .padding(horizontal = 12.dp)
            PartSlider(state, tool, mask, part, labels, shown)
        } else {
            Item(
                stringResource(part.label),
                part.toldOf(mask, labels),
                Modifier.selectable(false, role = Role.RadioButton) { tool.choose(part) },
            )
        }
    }
}

@Composable
private fun PartSlider(
    state: EditorState,
    tool: MaskTool,
    mask: Mask,
    part: MaskPart,
    labels: Labels,
    modifier: Modifier = Modifier,
    isInLine: Boolean = false,
    isChosen: Boolean = false,
) {
    val dial = dialOf(tool, mask, part, labels)
    if (dial == null) {
        BrightnessSlider(state, tool, mask, labels, modifier, isInLine, isChosen)
    } else {
        AmountSlider(state, dial, modifier, isInLine, track = part.setting?.track(), isChosen = isChosen)
    }
}

/** A slider with two ends for how bright the photo has to be where the [mask] is. All of it is no range. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BrightnessSlider(
    state: EditorState,
    tool: MaskTool,
    mask: Mask,
    labels: Labels,
    modifier: Modifier,
    isInLine: Boolean,
    isChosen: Boolean,
) {
    val name = stringResource(R.string.edit_mask_brightness)
    val back = stringResource(R.string.edit_neutral, name)
    val range = mask.brightness ?: BrightnessRange.ALL
    val told = range.told(labels)
    val haptics = LocalHapticFeedback.current
    val marks = remember { Marks(PERCENT, 5.0) }
    val ends = EleaTheme.colors.run { listOf(dark, light) }
    SliderLayout(
        title = { SliderTitle(name, isChosen) },
        number = {
            SliderNumber(told, back, enabled = mask.brightness != null) {
                state.change(tool.with(mask.copy(brightness = null)))
            }
        },
        slider = {
            RangeSlider(
                value = range.low.toFloat()..range.high.toFloat(),
                onValueChange = { ends ->
                    val (low, high) = ends.start.roundToInt().toDouble() to ends.endInclusive.roundToInt().toDouble()
                    val next = BrightnessRange(low, maxOf(low, high))
                    if (next == range) return@RangeSlider
                    (marks.tick(range.low, next.low) ?: marks.tick(range.high, next.high))
                        ?.let(haptics::performHapticFeedback)
                    state.begin()
                    state.show(tool.with(mask.copy(brightness = next.takeIf { it != BrightnessRange.ALL })))
                },
                Modifier.systemGestureExclusion().semantics {
                    contentDescription = name
                    stateDescription = told
                },
                valueRange = 0f..100f,
                onValueChangeFinished = state::end,
                track = { Track(ends) },
            )
        },
        isInLine,
        modifier,
    )
}

/** How the brush paints. */
@Composable
private fun BrushControls(
    tool: MaskTool,
    labels: Labels,
    isInLine: Boolean,
) = Column(Modifier.padding(horizontal = 24.dp)) {
    val brush = tool.brush
    // As high before the first stroke as after it, so that the photo stays where it is.
    Box(Modifier.heightIn(min = 48.dp), Alignment.CenterStart) {
        if (tool.mask == null) {
            Text(
                stringResource(R.string.edit_brush_about),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        } else {
            Row(Modifier.selectableGroup(), Arrangement.spacedBy(8.dp)) {
                IconChip(stringResource(R.string.edit_brush_paint), R.drawable.lucide_brush, !brush.erases) {
                    tool.change(brush.copy(erases = false))
                }
                IconChip(stringResource(R.string.edit_brush_erase), R.drawable.lucide_eraser, brush.erases) {
                    tool.change(brush.copy(erases = true))
                }
            }
        }
    }
    val size = Amount(brush.size, labels.number(brush.size.roundToInt()), Brush.SIZES, 1.0, Brush.MIDDLE)
    BrushSlider(tool, stringResource(R.string.edit_brush_size), size, isInLine) { brush.copy(size = it) }
    val softness = Amount(brush.softness, labels.number(brush.softness.roundToInt()), PERCENT, 1.0, SOFT)
    BrushSlider(tool, stringResource(R.string.edit_mask_feather), softness, isInLine) { brush.copy(softness = it) }
    if (tool.room == 0) {
        Text(
            stringResource(R.string.edit_brush_full),
            Modifier.padding(vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** Changes an [amount] of the brush, which is no step of the edit. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BrushSlider(
    tool: MaskTool,
    name: String,
    amount: Amount,
    isInLine: Boolean,
    change: (Double) -> Brush,
) {
    val back = stringResource(R.string.edit_neutral, name)
    val haptics = LocalHapticFeedback.current
    SliderLayout(
        title = { SliderTitle(name, isChosen = false) },
        number = {
            SliderNumber(amount.told, back, enabled = amount.value != amount.neutral) {
                tool.change(change(amount.neutral))
            }
        },
        slider = {
            Slider(
                value = amount.value.toFloat(),
                onValueChange = { place ->
                    val next = amount.stepAt(place)
                    amount.marks.tick(amount.value, next)?.let(haptics::performHapticFeedback)
                    tool.isSizing = true
                    tool.change(change(next))
                },
                Modifier.systemGestureExclusion().semantics {
                    contentDescription = name
                    stateDescription = amount.told
                },
                valueRange = amount.range.run { start.toFloat()..endInclusive.toFloat() },
                onValueChangeFinished = { tool.isSizing = false },
                track = { Track(colours = null, it, enabled = true) },
            )
        },
        isInLine,
        Modifier,
    )
}
