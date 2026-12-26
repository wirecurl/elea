package elea.android.ui.photos.edit

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import elea.android.R
import elea.android.ui.components.EleaIcon
import elea.android.ui.components.IconAction
import elea.android.ui.components.NoSystemBars
import elea.android.ui.components.ScreenOrientation
import elea.android.ui.components.TabItem
import elea.android.ui.components.TabRail
import elea.android.ui.photos.Labels
import elea.android.ui.theme.EleaTheme
import elea.android.ui.theme.Motion
import elea.engine.Section

/** The least room beside a photo for the names of the controls and their values. */
private val NarrowSide = 192.dp

/** What controls need that are more than a list of numbers. */
private val WideSide = 264.dp

/** By how much they grow with large text. */
private const val LARGEST = 1.4f

/** What the rail takes beside the photo. */
private val RailWidth = 64.dp

/**
 * Leaves the screen to the photo of [state] and has it turn as that lies, but not while it [is cropped][isCrop]. A phone
 * that is turned back calls [onLeave].
 */
@Composable
internal fun FullScreen(
    state: EditorState,
    isCrop: Boolean,
    onLeave: () -> Unit,
) {
    NoSystemBars()
    val lies = state.draft.crop.run { width > height }
    var isAcross by rememberSaveable { mutableStateOf(lies) }
    LaunchedEffect(lies, isCrop) { if (!isCrop) isAcross = lies }
    ScreenOrientation(isAcross, onLeave)
}

/**
 * The room beside the photo, which gets all it can fill of [width] and [height] but for [large][isWide] controls or
 * large text.
 */
internal fun sideOf(
    state: EditorState,
    isWide: Boolean,
    width: Dp,
    height: Dp,
    fontScale: Float = 1f,
): Dp {
    val larger = fontScale.coerceIn(1f, LARGEST)
    if (isWide) return WideSide * larger
    val least = NarrowSide * larger
    val photo = state.draft.crop.run { height * (this.width / this.height).toFloat() }
    return (width - RailWidth - photo).coerceIn(least, (width / 2).coerceAtLeast(least))
}

/** Lets the controls go while a finger [turns][isGone] one of them on the photo. */
@Composable
internal fun Modifier.fading(isGone: Boolean): Modifier {
    val shown by animateFloatAsState(
        if (isGone) 0f else 1f,
        if (isGone) Motion.fadeOut() else Motion.fadeIn(),
        label = "controls",
    )
    return graphicsLayer { alpha = shown }
}

/** The [tabs] beside the photo. */
@Composable
internal fun Rail(
    tabs: List<EditorTab>,
    selected: EditorTab,
    onSelect: (EditorTab) -> Unit,
    modifier: Modifier = Modifier,
) = TabRail(
    tabs.map { TabItem(stringResource(it.label), it.icon) },
    tabs.indexOf(selected),
    onSelect = { onSelect(tabs[it]) },
    modifier.padding(horizontal = 4.dp),
)

/** The name and value of the [dial] and where between its ends it is, over the photo for as long as it [turns][isShown]. */
@Composable
internal fun BoxScope.TurnSign(
    dial: Dial?,
    isShown: Boolean,
) {
    val shown by animateFloatAsState(
        if (isShown) 1f else 0f,
        if (isShown) Motion.fadeIn() else Motion.fadeOut(),
        label = "sign",
    )
    if (dial == null) return
    val colours = EleaTheme.colors
    Surface(
        Modifier
            .align(Alignment.TopCenter)
            .padding(16.dp)
            .graphicsLayer { alpha = shown }
            // The control tells the same.
            .clearAndSetSemantics {},
        shape = CircleShape,
        color = colours.markEdge,
        contentColor = colours.mark,
    ) {
        Text(
            "${dial.name}  ${dial.amount.told}",
            Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
            maxLines = 1,
            style = MaterialTheme.typography.titleMedium.copy(fontFeatureSettings = "tnum"),
        )
    }
    Canvas(
        Modifier
            .align(Alignment.BottomCenter)
            .padding(horizontal = 32.dp, vertical = 24.dp)
            .widthIn(max = 480.dp)
            .fillMaxWidth()
            .height(20.dp)
            .graphicsLayer { alpha = shown },
    ) {
        val amount = dial.amount
        val length = amount.range.endInclusive - amount.range.start
        val placeOf = { value: Double -> ((value - amount.range.start) / length).toFloat() * size.width }

        fun line(
            at: Float,
            width: Dp,
            height: Dp,
        ) {
            for ((colour, edge) in listOf(colours.markEdge to 1.dp, colours.mark to 0.dp)) {
                val room = Size((width + edge * 2).toPx(), (height + edge * 2).toPx())
                val corner = Offset(at - room.width / 2, (size.height - room.height) / 2)
                drawRoundRect(colour, corner, room, CornerRadius(room.width / 2))
            }
        }
        val ground = Size(size.width, 2.dp.toPx())
        drawRect(colours.markEdge, Offset(0f, center.y - 2.dp.toPx()), Size(size.width, 4.dp.toPx()))
        drawRect(colours.mark, Offset(0f, center.y - ground.height / 2), ground, alpha = 0.6f)
        line(placeOf(amount.neutral), 2.dp, 8.dp)
        line(placeOf(amount.value), 4.dp, 16.dp)
    }
}

/** Whether it is worth a word that a finger on the photo changes what is chosen. */
@Stable
internal class SwipeHint(
    private val preferences: SharedPreferences,
) {
    var isNew by mutableStateOf(!preferences.getBoolean(SWIPED, false))
        private set

    /** Somebody did it. */
    fun follow() {
        if (!isNew) return
        isNew = false
        preferences.edit { putBoolean(SWIPED, true) }
    }

    private companion object {
        const val SWIPED = "photo_swiped"
    }
}

@Composable
internal fun rememberSwipeHint(): SwipeHint {
    val context = LocalContext.current.applicationContext
    return remember(context) { SwipeHint(context.getSharedPreferences("hints", Context.MODE_PRIVATE)) }
}

/** Says that over the photo. */
@Composable
internal fun BoxScope.HintSign(isShown: Boolean) {
    val colours = EleaTheme.colors
    AnimatedVisibility(
        isShown,
        Modifier.align(Alignment.BottomCenter).padding(16.dp),
        enter = fadeIn(Motion.fadeIn()),
        exit = fadeOut(Motion.fadeOut()),
    ) {
        Text(
            stringResource(R.string.edit_swipe_hint),
            Modifier
                // A screen reader moves the slider beside it.
                .clearAndSetSemantics {}
                .clip(CircleShape)
                .background(colours.markEdge)
                .padding(horizontal = 16.dp, vertical = 6.dp),
            color = colours.mark,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** What there is to change with its values, below each other in little width: the slider of the chosen one, too. */
@Composable
internal fun AmountList(
    state: EditorState,
    offered: Offered,
    onChoose: (Enum<*>) -> Unit,
    labels: Labels,
    modifier: Modifier = Modifier,
) {
    val chosen = offered.chosen
    if (chosen is Section) {
        return Column(modifier.verticalScroll(rememberScrollState()).padding(bottom = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconAction(R.drawable.lucide_chevron_left, stringResource(R.string.edit_list_back)) {
                    onChoose(offered.settings.first())
                }
                Text(
                    stringResource(chosen.label),
                    Modifier.weight(1f).semantics { heading() },
                    style = MaterialTheme.typography.titleSmall,
                )
            }
            SectionControls(state, chosen, labels, scrolls = true)
        }
    }
    Column(modifier.verticalScroll(rememberScrollState()).padding(4.dp).selectableGroup()) {
        offered.settings.forEach { setting ->
            if (setting == chosen) {
                Amounts(
                    state,
                    setting,
                    labels,
                    Modifier
                        .clip(MaterialTheme.shapes.medium)
                        .background(MaterialTheme.colorScheme.secondaryContainer)
                        .padding(horizontal = 12.dp),
                )
            } else {
                Item(
                    stringResource(setting.label),
                    labels.amount(setting, state.colour[setting]),
                    Modifier.selectable(false, role = Role.RadioButton) { onChoose(setting) },
                )
            }
        }
        offered.sections.forEach { section ->
            Item(stringResource(section.label), null, Modifier.clickable { onChoose(section) })
        }
    }
}

/** A [name] with its [value], or without one what leads on. */
@Composable
internal fun Item(
    name: String,
    value: String?,
    modifier: Modifier,
) = Row(
    Modifier
        .clip(MaterialTheme.shapes.medium)
        .then(modifier)
        .fillMaxWidth()
        .heightIn(min = 48.dp)
        .padding(horizontal = 12.dp, vertical = 4.dp),
    Arrangement.spacedBy(8.dp),
    Alignment.CenterVertically,
) {
    val colour = MaterialTheme.colorScheme.onSurfaceVariant
    Text(
        name,
        Modifier.weight(1f),
        color = colour,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        style = MaterialTheme.typography.labelLarge,
    )
    if (value == null) {
        EleaIcon(R.drawable.lucide_chevron_right, null, size = 20.dp, tint = colour)
    } else {
        Text(
            value,
            color = colour,
            maxLines = 1,
            style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"),
        )
    }
}
