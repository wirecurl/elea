package elea.android.ui.photos.edit

import android.content.Context
import android.graphics.Bitmap
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import elea.android.R
import elea.android.ui.components.EleaIcon
import elea.android.ui.components.IconAction
import elea.android.ui.components.TabBar
import elea.android.ui.components.TabItem
import elea.android.ui.components.glassSource
import elea.android.ui.photos.Labels
import elea.android.ui.photos.PhoneImages
import elea.android.ui.photos.showEach
import elea.android.ui.photos.uneditedOf
import elea.android.ui.theme.Motion
import elea.core.ApiException
import elea.core.PhotoDraft
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.core.photoSizeOf
import elea.engine.Colour
import elea.engine.Setting
import elea.store.Asset
import elea.store.EditState
import elea.store.Library
import elea.store.MASKS_SINCE
import elea.store.PERSPECTIVE_SINCE
import elea.store.Resource
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.max

/** The controls stand beside the photo where there is less height than this for both, or more width than height. */
internal val Tall = 480.dp

internal val SidePanel = 380.dp

/** From this height on the panel has room for several rows of looks. */
internal val HighPanel = 420.dp

/** Changes how the photo of [asset] is shown, over everything else, until [onClose]. */
@Composable
internal fun PhotoEditor(
    asset: Asset,
    library: Library,
    edits: PhotoEdits,
    labels: Labels,
    onClose: () -> Unit,
) {
    val edit = asset.edit
    if (edit != null && !edit.isKnown) return UnknownEdit(onReset = { edits.reset(longArrayOf(asset.key)) }, onClose)
    var attempt by remember { mutableIntStateOf(0) }
    val context = LocalContext.current.applicationContext
    // The photo stays on the screen while the phone is turned.
    var source by retain(asset.key) { mutableStateOf<Source>(Source.Loading) }
    LaunchedEffect(asset.key, attempt) {
        if (source is Source.Ready) return@LaunchedEffect
        source = Source.Loading
        source = sourceOf(context, library, asset)
    }
    val title = stringResource(R.string.edit_title)
    var back by remember { mutableFloatStateOf(0f) }
    Surface(
        Modifier
            .fillMaxSize()
            .graphicsLayer {
                val scale = 1 - 0.1f * back
                scaleX = scale
                scaleY = scale
                alpha = 1 - 0.5f * back
            }.semantics { paneTitle = title },
        color = MaterialTheme.colorScheme.background,
    ) {
        when (val photo = source) {
            is Source.Ready -> {
                val state = rememberEditorState(asset, photo)
                val masks = rememberSaveable(asset.key, saver = MaskTool.saver(state)) { MaskTool(state) }
                val darkroom = rememberDarkroom(photo, state, library, masks::area)
                val looks = rememberLooks(photo, state, library, asset.key)
                val presets = retain(library) { NewPresets(create = library.presets::create) }
                val small = with(LocalDensity.current) { HistoryTile.roundToPx() }
                val history =
                    remember(photo, state) {
                        EditHistory(state, LibraryHistory(library, asset.key), small) { photo.image.toPixels() }
                    }
                DisposableEffect(history) { onDispose(history::close) }
                LaunchedEffect(library) { unlessRefused { library.serverEditing.refresh() } }
                val editing by library.serverEditing.level.collectAsStateWithLifecycle()
                val desk =
                    Desk(
                        EditorTab.entries.filter { editing >= it.since },
                        detailOn(editing),
                        editing >= PERSPECTIVE_SINCE,
                        state,
                        masks,
                        darkroom,
                        looks,
                        history,
                        presets,
                        labels,
                    )
                val zoom = rememberSaveable(asset.key, saver = StageZoom.Saver) { StageZoom() }
                CloseUps(asset, library, photo, state, zoom)
                Editor(
                    desk,
                    zoom,
                    edit?.state,
                    edits.isSaving,
                    { back = it },
                    onClose,
                ) {
                    state.end()
                    edits.save(asset.key, state.trail)
                }
            }

            Source.Loading, Source.Missing -> {
                FollowBack({ back = it }, onClose)
                Absent(photo is Source.Missing, onRetry = { attempt += 1 }, onClose)
            }
        }
    }
    CloseOnceSaved(edits, onClose)
}

/** Shows the [photo] in the light and colour of the [state], and draws the [area] of a mask. */
@Composable
internal fun rememberDarkroom(
    photo: Source.Ready,
    state: EditorState,
    library: Library,
    area: () -> MaskArea? = { null },
): Darkroom {
    // It outlasts the activity.
    val resources = LocalContext.current.applicationContext.resources
    val darkroom =
        retain(photo) {
            darkroomOf(photo.negative, resources) { sha256, fetch ->
                unlessRefused { library.presets.table(sha256, fetch) }
            }
        }
    LaunchedEffect(darkroom, state) {
        // The graphics chip takes the pixels of the photo anew with each frame.
        val isLive = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
        val pixels = if (isLive) flowOf(null) else snapshotFlow { photo.negative.closeUp }
        darkroom.develop(snapshotFlow { state.now.recipe }, pixels, snapshotFlow(area))
    }
    return darkroom
}

/** What can be laid on the [photo] with this [key]. */
@Composable
internal fun rememberLooks(
    photo: Source.Ready,
    state: EditorState,
    library: Library,
    key: Long,
): Looks {
    val side = with(LocalDensity.current) { TileSide.roundToPx() }
    val looks =
        remember(photo, state) { Looks(state, LibraryLooks(library, key), side) { photo.image.toPixels() } }
    DisposableEffect(looks) { onDispose(looks::close) }
    return looks
}

/** What is edited: the photo without its edit. */
internal sealed interface Source {
    data object Loading : Source

    /** Neither the phone nor, just now, the server has it. */
    data object Missing : Source

    class Ready(
        val image: Bitmap,
        val size: PhotoSize,
    ) : Source {
        val negative = Negative(image)
    }
}

internal suspend fun sourceOf(
    context: Context,
    library: Library,
    asset: Asset,
): Source {
    val image =
        try {
            uneditedOf(library, PhoneImages(context, library.phone), asset.key)
        } catch (_: ApiException) {
            null
        } ?: return Source.Missing
    return sourceOf(asset, image)
}

internal fun sourceOf(
    asset: Asset,
    image: Bitmap,
) = Source.Ready(image, photoSizeOf(asset.file.pixels, PhotoSize(image.width, image.height)))

private val Resource.pixels: PhotoSize?
    get() = width?.let { width -> height?.let { PhotoSize(width, it) } }

/** Saving goes on while the phone is turned, and the editor that comes back must know it when it is done. */
@Composable
private fun CloseOnceSaved(
    edits: PhotoEdits,
    onClose: () -> Unit,
) {
    var saves by retain { mutableStateOf(false) }
    LaunchedEffect(edits.isSaving) {
        if (edits.isSaving) {
            saves = true
        } else if (saves) {
            onClose()
        }
    }
}

/** The photo of [asset] as it is shown, for changes that start there. */
@Composable
internal fun rememberEditorState(
    asset: Asset,
    photo: Source.Ready,
): EditorState =
    rememberSaveable(asset.key, saver = EditorState.Saver) {
        val draft = PhotoDraft.of(asset.edit?.settings ?: PhotoEdit.NONE, photo.size)
        val colour = asset.edit?.colour?.let(Colour::of) ?: Colour.PLAIN
        EditorState(Step(draft, colour, asset.edit?.masks.orEmpty()))
    }

/** Follows the finger on its way back with [onMove], from 0 to 1, and ends with [onBack] unless that is called off. */
@Composable
private fun FollowBack(
    onMove: (Float) -> Unit,
    onBack: () -> Unit,
) = PredictiveBackHandler { events ->
    try {
        events.collect { onMove(it.progress) }
        onBack()
    } catch (e: CancellationException) {
        onMove(0f)
        throw e
    }
}

/** What can be changed, each with its own controls, on servers that draw it. */
internal enum class EditorTab(
    @StringRes val label: Int,
    @DrawableRes val icon: Int,
    /** From which level of [elea.store.ServerEditing] on. */
    val since: Int = 0,
) {
    CROP(R.string.edit_crop, R.drawable.lucide_crop),
    LOOKS(R.string.looks, R.drawable.lucide_swatch_book),
    LIGHT(R.string.edit_light, R.drawable.lucide_sun),
    COLOUR(R.string.edit_colour, R.drawable.lucide_palette),
    DETAIL(R.string.edit_detail, R.drawable.lucide_sparkles, since = 1),
    MASKS(R.string.edit_masks, R.drawable.lucide_circle_dashed, since = MASKS_SINCE),
}

/** What an editor works with, and what of it the server draws. */
@Stable
internal class Desk(
    val tabs: List<EditorTab>,
    val detail: List<Setting>,
    val tilts: Boolean,
    val state: EditorState,
    val masks: MaskTool,
    val darkroom: Darkroom,
    val looks: Looks,
    val history: EditHistory,
    val presets: NewPresets,
    val labels: Labels,
) {
    /** The settings and sections on a [tab], of which the user [chose] one; null when it has other controls. */
    fun offered(
        tab: EditorTab,
        chose: Enum<*>?,
    ): Offered? =
        when (tab) {
            EditorTab.CROP, EditorTab.LOOKS, EditorTab.MASKS -> null
            EditorTab.LIGHT -> Offered(LIGHT, LIGHT_SECTIONS, chose)
            EditorTab.COLOUR -> Offered(COLOUR, COLOUR_SECTIONS, chose)
            EditorTab.DETAIL -> Offered(detail, emptyList(), chose)
        }
}

@Composable
private fun Editor(
    desk: Desk,
    zoom: StageZoom,
    saved: EditState?,
    isSaving: Boolean,
    onBack: (Float) -> Unit,
    onClose: () -> Unit,
    onSave: () -> Unit,
) {
    val (state, darkroom) = desk.state to desk.darkroom
    var asks by rememberSaveable { mutableStateOf(false) }
    var opened by rememberSaveable { mutableStateOf(EditorTab.CROP) }
    val tab = if (opened in desk.tabs) opened else EditorTab.CROP
    val needsDetail =
        tab == EditorTab.DETAIL || (tab == EditorTab.MASKS && desk.masks.part.setting in Recipe.DETAILS)
    LaunchedEffect(needsDetail, darkroom) { if (needsDetail) darkroom.expectDetail() }
    // Saved again, an edit the server could not draw is tried once more.
    val canSave = !isSaving && (state.isChanged || saved == EditState.FAILED)
    val leave = { if (state.isChanged) asks = true else onClose() }
    // What asks first does not go along with the finger.
    FollowBack({ if (!state.isChanged) onBack(it) }) { if (!isSaving) leave() }
    var isFull by rememberSaveable { mutableStateOf(false) }
    BackHandler(isFull) { isFull = false }
    var showsHistory by rememberSaveable { mutableStateOf(false) }
    val closeHistory = { showsHistory = false }
    BackHandler(showsHistory, closeHistory)
    val isCrop = tab == EditorTab.CROP && !showsHistory
    if (isFull) FullScreen(state, isCrop, onLeave = { isFull = false })
    val messages = remember { SnackbarHostState() }
    PresetsSaved(desk.presets, messages)
    var chosen by rememberSaveable { mutableStateOf(emptyMap<EditorTab, Enum<*>>()) }
    val offered = desk.offered(tab, chosen[tab])
    val dial = if (showsHistory) null else dialOn(tab, offered, desk)
    var turns by remember { mutableStateOf(false) }
    // What the finger looks at is the photo.
    val controls = Modifier.fading(turns && isFull)
    val hint = rememberSwipeHint()
    var begun by remember { mutableStateOf(state.trail) }
    val onTurn = { isTurning: Boolean ->
        turns = isTurning
        if (isTurning) {
            begun = state.trail
        } else if (state.trail != begun) {
            hint.follow()
        }
    }
    val bar: @Composable () -> Unit = {
        Bar(state, isCrop, canSave, isSaving, isFull, { isFull = it }, { showsHistory = true }, leave, onSave)
        if (darkroom.isLacking) LackingNote()
    }
    val stage: @Composable (Modifier) -> Unit = { modifier ->
        Box(modifier) {
            Stage(isCrop, tab == EditorTab.MASKS && !showsHistory, desk, zoom, dial, onTurn, messages)
            if (isFull) {
                TurnSign(dial, turns)
                HintSign(isShown = hint.isNew && dial != null && !turns)
            }
        }
    }
    val choose = { control: Enum<*> -> chosen = chosen + (tab to control) }
    val tools: @Composable (ToolSpace, Modifier) -> Unit = { space, modifier ->
        if (showsHistory) {
            HistoryPanel(desk.history, desk.labels, closeHistory, modifier)
        } else {
            Tools(desk, tab, offered, choose, messages, space, modifier)
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding()) {
        val (width, height) = maxWidth to maxHeight
        if (height < Tall || width > height * 1.2f) {
            Row {
                if (isFull) Rail(desk.tabs, tab, { opened = it }, controls.align(Alignment.CenterVertically))
                stage(Modifier.weight(1f).fillMaxHeight())
                val isWide = showsHistory || offered?.chosen !is Setting
                val side =
                    if (isFull) {
                        sideOf(state, isWide, width, height, LocalDensity.current.fontScale)
                    } else {
                        SidePanel.coerceAtMost(width / 2)
                    }
                val room by animateDpAsState(side, Motion.control(), label = "side")
                // The photo glides to its new size, and the controls are laid out for theirs but once.
                val whole = Modifier.wrapContentWidth(Alignment.Start, unbounded = true).width(side)
                Column(
                    controls
                        .width(room)
                        .fillMaxHeight()
                        .clipToBounds()
                        .then(whole),
                ) {
                    bar()
                    tools(if (isFull) ToolSpace.NARROW else ToolSpace.BESIDE, Modifier.weight(1f))
                    if (!showsHistory && !isFull) {
                        val space = PaddingValues(start = 12.dp, end = 12.dp, bottom = 4.dp)
                        Tabs(desk.tabs, tab, { opened = it }, space, Modifier.align(Alignment.CenterHorizontally))
                    }
                }
            }
        } else {
            Column {
                Column(controls) { bar() }
                stage(Modifier.weight(1f).fillMaxWidth())
                Column(controls.animateContentSize(Motion.control())) {
                    // Large text must leave some of the photo.
                    val room = if (showsHistory) Modifier.height(height / 2) else Modifier.heightIn(max = height / 2)
                    tools(if (isFull) ToolSpace.LOW else ToolSpace.BELOW, room)
                    if (!showsHistory) {
                        val space = PaddingValues(12.dp, 4.dp, 12.dp, 12.dp)
                        Tabs(desk.tabs, tab, { opened = it }, space, Modifier.align(Alignment.CenterHorizontally))
                    }
                }
            }
        }
    }
    if (desk.presets.isOpen) {
        val groups =
            remember(desk.looks.offers) {
                desk.looks.offers
                    .shelves(desk.labels.sorting())
                    .mapNotNull { it.group }
            }
        PresetDialog(desk.presets, state.colour.adjustments, groups)
    }
    if (asks) {
        DiscardDialog(
            onDiscard = {
                asks = false
                onClose()
            },
            onDismiss = { asks = false },
        )
    }
}

/** What a finger on the photo turns; null when the controls have no number that is chosen. */
@Composable
private fun dialOn(
    tab: EditorTab,
    offered: Offered?,
    desk: Desk,
): Dial? {
    val (state, labels) = desk.state to desk.labels
    val setting = offered?.chosen as? Setting
    return when {
        setting != null -> dialOf(state, setting, labels)
        tab == EditorTab.LOOKS && state.colour.style?.isMixable == true -> strengthOf(state, labels)
        tab == EditorTab.MASKS -> dialOf(desk.masks, labels)
        else -> null
    }
}

/** Where the controls of a tab are. */
internal enum class ToolSpace {
    /** Below the photo. */
    BELOW,

    /** Below it with as little height as possible. */
    LOW,

    BESIDE,

    /** Beside it with as little width as possible. */
    NARROW,
}

/** The controls of a [tab]. */
@Composable
private fun Tools(
    desk: Desk,
    tab: EditorTab,
    offered: Offered?,
    onChoose: (Enum<*>) -> Unit,
    messages: SnackbarHostState,
    space: ToolSpace,
    modifier: Modifier,
) {
    val (state, labels) = desk.state to desk.labels
    val isBeside = space == ToolSpace.BESIDE || space == ToolSpace.NARROW
    var showsTilts by rememberSaveable { mutableStateOf(false) }
    BoxWithConstraints(modifier, if (isBeside) Alignment.Center else Alignment.TopStart) {
        val low = Modifier.padding(vertical = if (space == ToolSpace.LOW) 0.dp else 8.dp)
        val room = Modifier.verticalScroll(rememberScrollState()).then(low)
        when {
            offered != null -> {
                when (space) {
                    ToolSpace.BELOW -> ChosenAmount(state, offered, onChoose, labels, isInLine = false, low)
                    ToolSpace.LOW -> ChosenAmount(state, offered, onChoose, labels, isInLine = fitsInLine(), low)
                    ToolSpace.BESIDE -> Amounts(state, offered, onChoose, labels, room)
                    ToolSpace.NARROW -> AmountList(state, offered, onChoose, labels, Modifier.fillMaxSize())
                }
            }

            tab == EditorTab.LOOKS -> {
                val (looks, scope, resources) =
                    Triple(desk.looks, rememberCoroutineScope(), LocalResources.current)
                // What a switch did to the photo is worth a word, but none that waits for the one before.
                val onTell = { text: Int ->
                    messages.currentSnackbarData?.dismiss()
                    scope.launch { messages.showSnackbar(resources.getString(text)) }
                    Unit
                }
                val isHigh = space == ToolSpace.BESIDE && maxHeight >= HighPanel
                val place =
                    when {
                        isHigh -> LookSpace.BESIDE_HIGH
                        isBeside -> LookSpace.BESIDE
                        else -> LookSpace.BELOW
                    }
                val whole = if (isHigh) Modifier.fillMaxSize().then(low) else room
                LookControls(state, looks, labels, desk.presets::open, onTell, place, whole)
            }

            tab == EditorTab.MASKS -> {
                MaskControls(state, desk.masks, labels, space, if (isBeside) Modifier.fillMaxSize() else low)
            }

            else -> {
                CropControls(state, labels, desk.tilts, showsTilts, { showsTilts = it }, room)
            }
        }
    }
}

@Composable
private fun Stage(
    isCrop: Boolean,
    isMasks: Boolean,
    desk: Desk,
    zoom: StageZoom,
    dial: Dial?,
    onTurn: (Boolean) -> Unit,
    messages: SnackbarHostState,
) = Box(Modifier.fillMaxSize()) {
    val whole = Modifier.fillMaxSize()
    val grain = rememberGrain(desk.state, desk.darkroom, zoom, isCropping = isCrop)
    val cropped by animateFloatAsState(if (isCrop) 1f else 0f, Motion.control(), label = "crop")
    val (margin, share) = with(LocalDensity.current) { CropMargin.toPx() } * cropped to 1 - cropped
    // While it is cropped all of the photo shows, with some room around it, and it glides from one to the other.
    SideEffect {
        desk.state.margin = margin
        zoom.share = share
    }
    if (isCrop) {
        CropStage(desk.state, desk.darkroom, zoom, desk.labels, whole)
    } else {
        PhotoStage(desk.state, desk.darkroom, grain, zoom, dial, whole, desk.masks.takeIf { isMasks }, onTurn)
        if (isMasks) MaskStage(desk.state, desk.masks, desk.darkroom, zoom, desk.labels, whole)
    }
    SnackbarHost(messages, Modifier.align(Alignment.BottomCenter))
}

/** Tells in [messages] which presets were saved. */
@Composable
private fun PresetsSaved(
    presets: NewPresets,
    messages: SnackbarHostState,
) {
    val resources = LocalResources.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(presets, messages, resources, lifecycle) {
        presets.saved.showEach(lifecycle) { messages.showSnackbar(resources.getString(R.string.preset_saved, it)) }
    }
}

/** A place of its own for the bar with some [space] around it, so that it covers nothing. */
@Composable
private fun Tabs(
    tabs: List<EditorTab>,
    selected: EditorTab,
    onSelect: (EditorTab) -> Unit,
    space: PaddingValues,
    modifier: Modifier,
) = Box(modifier) {
    // The page below the editor must not show through the glass.
    Spacer(Modifier.matchParentSize().glassSource(depth = 2f).background(MaterialTheme.colorScheme.background))
    TabBar(
        tabs.map { TabItem(stringResource(it.label), it.icon) },
        tabs.indexOf(selected),
        onSelect = { onSelect(tabs[it]) },
        Modifier.padding(space),
    )
}

@Composable
private fun Bar(
    state: EditorState,
    isCrop: Boolean,
    canSave: Boolean,
    isSaving: Boolean,
    isFull: Boolean,
    onFull: (Boolean) -> Unit,
    onHistory: () -> Unit,
    onLeave: () -> Unit,
    onSave: () -> Unit,
) {
    BarLayout(Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
        IconAction(R.drawable.lucide_x, stringResource(R.string.edit_close), enabled = !isSaving, onClick = onLeave)
        Row {
            IconAction(R.drawable.lucide_undo_2, stringResource(R.string.undo), enabled = state.canUndo) {
                state.undo()
            }
            IconAction(
                R.drawable.lucide_redo_2,
                stringResource(R.string.edit_redo),
                enabled = state.canRedo,
                onClick = state::redo,
            )
            // The controls beside the photo have no room for another one, and holding the photo does the same.
            if (!isFull) CompareButton(state, isCrop)
            val (icon, name) =
                if (isFull) {
                    R.drawable.lucide_minimize to R.string.edit_full_leave
                } else {
                    R.drawable.lucide_maximize to R.string.edit_full
                }
            IconAction(icon, stringResource(name)) { onFull(!isFull) }
            MoreMenu(state, onHistory)
        }
        // With less at the sides than usual, all of it has room in one line on a narrow phone, in German too.
        val sides = PaddingValues(horizontal = 16.dp, vertical = 8.dp)
        Button(onSave, Modifier.padding(end = 8.dp), enabled = canSave, contentPadding = sides) {
            if (isSaving) {
                CircularProgressIndicator(Modifier.size(18.dp), LocalContentColor.current, 2.dp)
            } else {
                Text(stringResource(R.string.save), maxLines = 1)
            }
        }
    }
}

/** What is seldom wanted. */
@Composable
private fun MoreMenu(
    state: EditorState,
    onHistory: () -> Unit,
) {
    var isOpen by remember { mutableStateOf(false) }
    Box {
        IconAction(R.drawable.lucide_ellipsis_vertical, stringResource(R.string.more_actions)) { isOpen = true }
        DropdownMenu(isOpen, onDismissRequest = { isOpen = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.history_title)) },
                onClick = {
                    isOpen = false
                    onHistory()
                },
                leadingIcon = { EleaIcon(R.drawable.lucide_rotate_ccw_clock, null, size = 20.dp) },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.action_reset_edit)) },
                onClick = {
                    isOpen = false
                    state.reset()
                },
                enabled = !state.isOriginal,
                leadingIcon = { EleaIcon(R.drawable.lucide_rotate_ccw, null, size = 20.dp) },
            )
        }
    }
}

/** What closes, the tools and what saves in one line. Where that is too narrow, the tools get the one below. */
@Composable
private fun BarLayout(
    modifier: Modifier,
    content: @Composable () -> Unit,
) = Layout(content, modifier) { parts, room ->
    val (close, tools, save) = parts.map { it.measure(room.copy(minWidth = 0, minHeight = 0)) }
    val width = room.maxWidth
    val top = max(close.height, save.height)
    val fits = close.width + tools.width + save.width <= width
    layout(width, if (fits) max(top, tools.height) else top + tools.height) {
        val line = if (fits) max(top, tools.height) else top
        close.placeRelative(0, (line - close.height) / 2)
        save.placeRelative(width - save.width, (line - save.height) / 2)
        if (fits) {
            val space = width - close.width - tools.width - save.width
            tools.placeRelative(close.width + space / 2, (line - tools.height) / 2)
        } else {
            tools.placeRelative((width - tools.width) / 2, line)
        }
    }
}

/** Says why the photo looks plain here. */
@Composable
internal fun LackingNote() =
    Text(
        stringResource(R.string.edit_light_stays),
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodySmall,
    )

/**
 * Shows the original, or with light and colour the photo without those, for as long as it is held; a screen reader,
 * which holds nothing, switches it.
 */
@Composable
private fun CompareButton(
    state: EditorState,
    isCrop: Boolean,
) {
    val label = stringResource(if (isCrop) R.string.edit_compare else R.string.edit_compare_colour)
    val without = if (isCrop) R.string.edit_shows_original else R.string.edit_shows_plain
    val shows = stringResource(if (state.compares) without else R.string.edit_shows_edit)
    val touches = remember { MutableInteractionSource() }
    val isHeld by touches.collectIsPressedAsState()
    LaunchedEffect(isHeld) { state.compares = isHeld }
    IconButton(
        onClick = {},
        Modifier.semantics {
            contentDescription = label
            stateDescription = shows
            onClick {
                state.compares = !state.compares
                true
            }
        },
        enabled = if (isCrop) !state.isOriginal else !state.isPlain,
        interactionSource = touches,
    ) { EleaIcon(R.drawable.lucide_columns_2, null) }
}

/** Instead of a photo that is on its way or [isMissing]. */
@Composable
internal fun Absent(
    isMissing: Boolean,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    @StringRes close: Int = R.string.edit_close,
) {
    Box(Modifier.fillMaxSize().safeDrawingPadding()) {
        Box(Modifier.padding(4.dp)) {
            IconAction(R.drawable.lucide_x, stringResource(close), onClick = onClose)
        }
        if (isMissing) {
            Column(
                Modifier.align(Alignment.Center).padding(32.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterHorizontally,
            ) {
                Text(stringResource(R.string.edit_missing), textAlign = TextAlign.Center)
                Button(onRetry) { Text(stringResource(R.string.try_again)) }
            }
        } else {
            CircularProgressIndicator(Modifier.align(Alignment.Center))
        }
    }
}

@Composable
private fun DiscardDialog(
    onDiscard: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.edit_discard_title)) },
        text = { Text(stringResource(R.string.edit_discard_text)) },
        confirmButton = { TextButton(onDiscard) { Text(stringResource(R.string.edit_discard)) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.edit_go_on)) } },
    )
}

/** An edit of a newer app, of which this one would lose what it does not know. */
@Composable
private fun UnknownEdit(
    onReset: () -> Unit,
    onClose: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.edit_unknown_title)) },
        text = { Text(stringResource(R.string.edit_unknown_text)) },
        confirmButton = { TextButton(onClose) { Text(stringResource(R.string.viewer_close)) } },
        dismissButton = {
            TextButton(
                {
                    onReset()
                    onClose()
                },
            ) { Text(stringResource(R.string.action_reset_edit)) }
        },
    )
}
