package elea.android.ui.places

import android.content.Context
import android.graphics.Bitmap
import androidx.annotation.StringRes
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.RetainObserver
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import elea.android.R
import elea.android.ui.Nav
import elea.android.ui.PlaceRoute
import elea.android.ui.collections.PinAction
import elea.android.ui.components.GroupRow
import elea.android.ui.components.IconAction
import elea.android.ui.components.Page
import elea.android.ui.components.PageScroll
import elea.android.ui.components.Readable
import elea.android.ui.components.pageScroll
import elea.android.ui.components.rowGroup
import elea.android.ui.photos.Absence
import elea.android.ui.photos.CoverImage
import elea.android.ui.photos.Empty
import elea.android.ui.photos.ImageLoader
import elea.android.ui.photos.Labels
import elea.android.ui.photos.LeftOutFilter
import elea.android.ui.photos.PhotosPage
import elea.android.ui.photos.Pill
import elea.android.ui.photos.ShownLibraries
import elea.android.ui.photos.Statement
import elea.android.ui.photos.rememberLabels
import elea.android.ui.photos.rememberPhotos
import elea.android.ui.photos.rememberPhotosState
import elea.android.ui.photos.thumbnails
import elea.android.ui.photos.wantCovers
import elea.store.Library
import elea.store.Pin
import elea.store.Place
import elea.store.PlaceNames
import elea.store.PlaceSummary
import elea.store.Problem
import elea.store.Subject
import elea.store.TileLook
import elea.store.TimelineView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** How the page shows the places; [key] is what is stored. */
internal enum class PlacesLayout(
    val key: String,
) {
    MAP("map"),
    LIST("list"),
    ;

    val other: PlacesLayout get() = if (this == MAP) LIST else MAP

    companion object {
        /** The stored choice, or the map when there is none that is known. */
        fun of(key: String?): PlacesLayout = entries.firstOrNull { it.key == key } ?: MAP
    }
}

private const val LAYOUT = "layout"

/** What outlasts a rotation of the page: the covers and the tiles in memory. */
@Stable
private class PlacesImages(
    context: Context,
    library: Library,
    look: TileLook,
) : RetainObserver {
    private val work = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val covers: ImageLoader<Bitmap> = thumbnails(context, library, work, most = 64L shl 20)
    val tiles = Tiles(work, library, look)

    fun retry() {
        covers.retry()
        tiles.retry()
    }

    override fun onRetained() = Unit

    override fun onEnteredComposition() = Unit

    override fun onExitedComposition() = Unit

    override fun onRetired() = work.cancel()

    override fun onUnused() = work.cancel()
}

private val NoPlaces = Absence(R.drawable.lucide_map_pin, R.string.places_empty_title, R.string.places_empty_text)

/** The way to the page of a place. */
internal val PlaceSummary.route: PlaceRoute
    get() = PlaceRoute(id, place.city, place.region, place.countryCode, place.german?.city, place.german?.region)

/** The places where photos and videos were taken, on a map or in a list. */
@Composable
internal fun PlacesPage(
    library: Library,
    libraries: ShownLibraries,
    nav: Nav,
) {
    val context = LocalContext.current.applicationContext
    val preferences = remember(context) { context.getSharedPreferences("places", Context.MODE_PRIVATE) }
    var layout by remember(preferences) { mutableStateOf(PlacesLayout.of(preferences.getString(LAYOUT, null))) }
    val scope = libraries.scope
    val places by remember(library, scope) { library.places(scope) }.collectAsStateWithLifecycle(null)
    val status by library.status.collectAsStateWithLifecycle()
    val look = tileLook()
    val images = retain(library, look) { PlacesImages(context, library, look) }
    val map = rememberSaveable(scope, saver = MapState.Saver) { MapState() }
    val list = rememberLazyListState()
    val empty = rememberScrollState()
    val labels = rememberLabels()
    val work = rememberCoroutineScope()
    val open = { summary: PlaceSummary -> nav.open(summary.route) }
    LaunchedEffect(images, status.problem) { if (status.problem == null) images.retry() }

    val shown = places
    val onMap = layout == PlacesLayout.MAP && !shown.isNullOrEmpty()
    val scroll =
        remember(onMap, shown.isNullOrEmpty()) {
            when {
                onMap -> PageScroll { 0 }
                shown.isNullOrEmpty() -> empty.pageScroll()
                else -> list.pageScroll()
            }
        }
    Page(
        stringResource(R.string.places),
        scroll,
        onBack = nav::back,
        compact = onMap,
        actions = {
            LeftOutFilter(libraries)
            PinAction(Pin.Places)
            if (!shown.isNullOrEmpty()) {
                LayoutButton(layout.other) {
                    layout = layout.other
                    preferences.edit { putString(LAYOUT, layout.key) }
                }
            }
        },
    ) { covered ->
        when {
            // Reading the store takes less than the page takes to come in; a spinner would only flash.
            shown == null -> {}

            shown.isEmpty() -> {
                Empty(NoPlaces, status, empty, covered) { work.launch { library.refresh() } }
            }

            onMap -> {
                map.places = shown
                PlacesMap(
                    map,
                    images.tiles,
                    images.covers,
                    labels,
                    open,
                    Modifier.fillMaxSize().padding(top = covered.calculateTopPadding()),
                ) {
                    MapPill(
                        images.tiles.problem ?: MapProblem.OFFLINE.takeIf { status.problem == Problem.OFFLINE },
                        onRetry = {
                            images.retry()
                            work.launch { library.refresh() }
                        },
                    )
                }
            }

            else -> {
                PlacesList(shown, images.covers, labels, list, covered, open)
            }
        }
    }
}

/** Changes to the other way to show the places. */
@Composable
private fun LayoutButton(
    to: PlacesLayout,
    onClick: () -> Unit,
) = when (to) {
    PlacesLayout.MAP -> {
        IconAction(R.drawable.lucide_map, stringResource(R.string.places_show_map), onClick = onClick)
    }

    PlacesLayout.LIST -> {
        IconAction(
            R.drawable.lucide_list,
            stringResource(R.string.places_show_list),
            onClick = onClick,
        )
    }
}

/** Says why parts of the map are missing. */
@Composable
internal fun MapPill(
    problem: MapProblem?,
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val text =
        when (problem) {
            MapProblem.OFFLINE -> stringResource(R.string.places_map_offline)
            MapProblem.UNAVAILABLE -> stringResource(R.string.places_map_unavailable)
            null -> null
        }
    Pill(text, modifier, fails = true, onRetry = onRetry)
}

/** [name] leads to [link]; [before] says what comes from there. */
private class Credit(
    val before: String?,
    val name: String,
    val link: String,
)

@Composable
private fun Credits(
    credits: List<Credit>,
    modifier: Modifier = Modifier,
) {
    val style = TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline))
    val text =
        buildAnnotatedString {
            credits.forEachIndexed { index, credit ->
                if (index > 0) append(" · ")
                credit.before?.let { append("$it ") }
                withLink(LinkAnnotation.Url(credit.link, style)) { append(credit.name) }
            }
        }
    Text(text, modifier, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
}

/** The places by country, the countries by name; in each the place with the most photos first, those alike by name. */
internal fun byCountry(
    places: List<PlaceSummary>,
    name: (String) -> String,
    city: (Place) -> String,
    order: Comparator<in String>,
): List<Pair<String, List<PlaceSummary>>> =
    places
        .groupBy { it.place.countryCode }
        .map { (code, all) ->
            name(code) to
                all.sortedWith(compareByDescending<PlaceSummary> { it.count }.thenBy(order) { city(it.place) })
        }.sortedWith { a, b -> order.compare(a.first, b.first) }

private val CoverSize = 56.dp

@Composable
private fun PlacesList(
    places: List<PlaceSummary>,
    covers: ImageLoader<Bitmap>,
    labels: Labels,
    state: LazyListState,
    contentPadding: PaddingValues,
    onOpen: (PlaceSummary) -> Unit,
) {
    val pixels = with(LocalDensity.current) { CoverSize.roundToPx() }
    val countries = remember(places, labels) { byCountry(places, labels::country, labels::city, labels.sorting()) }
    LaunchedEffect(places, covers, state, pixels) {
        val byId = places.associateBy { it.id }
        snapshotFlow { state.layoutInfo.visibleItemsInfo.mapNotNull { byId[it.key] } }
            .collect { inView -> covers.wantCovers(inView.map { it.cover }, pixels) }
    }
    LazyColumn(Modifier.fillMaxSize(), state, contentPadding) {
        countries.forEach { (country, inCountry) ->
            rowGroup(country, inCountry, { it.id }) { summary ->
                GroupRow(
                    labels.city(summary.place),
                    summary =
                        listOfNotNull(
                            labels.region(summary.place),
                            labels.count(R.plurals.timeline_count, summary.count),
                        ).joinToString(" · "),
                    leading = {
                        CoverImage(summary.cover, covers, Modifier.size(CoverSize).clip(RoundedCornerShape(12.dp)))
                    },
                ) { onOpen(summary) }
            }
        }
        item {
            Readable {
                Credits(
                    listOf(
                        Credit(stringResource(R.string.places_credit), "GeoNames", "https://www.geonames.org/"),
                        Credit(null, "CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/"),
                    ),
                    Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 24.dp),
                )
            }
        }
    }
}

/** The photos and videos from one place. */
@Composable
internal fun PlacePage(
    library: Library,
    libraries: ShownLibraries,
    route: PlaceRoute,
    onBack: () -> Unit,
) {
    val photos = rememberPhotos(library, TimelineView.LIBRARY, libraries.scope, Subject(place = route.id))
    val state = rememberPhotosState()
    val labels = rememberLabels()
    val german = route.germanCity?.let { PlaceNames(it, route.germanRegion) }
    val place = Place(route.city, route.region, route.countryCode, german)
    val count = photos.timeline?.size
    val nothing: (@Composable (PaddingValues) -> Unit)? =
        if (count == 0) {
            { covered ->
                Statement(
                    R.drawable.lucide_map_pin,
                    R.string.place_empty_title,
                    R.string.place_empty_text,
                    state.empty,
                    covered,
                )
            }
        } else {
            null
        }
    PhotosPage(
        photos,
        labels.city(place),
        state,
        onBack,
        actions = {
            LeftOutFilter(libraries)
            PinAction(Pin.OfPlace(route.id))
        },
        header = {
            val area = listOfNotNull(labels.region(place), labels.country(place.countryCode)).joinToString()
            Text(
                listOfNotNull(area, count?.let { labels.count(R.plurals.timeline_count, it) }).joinToString(" · "),
                Modifier
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                    .padding(start = 20.dp, end = 20.dp, bottom = 12.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        },
        instead = nothing,
    )
}
