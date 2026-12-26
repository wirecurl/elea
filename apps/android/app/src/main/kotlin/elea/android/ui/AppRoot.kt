package elea.android.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import elea.android.EleaApp
import elea.android.Opening
import elea.android.R
import elea.android.memories.LocalReminders
import elea.android.session.rememberLocalNetworkAccess
import elea.android.ui.albums.AlbumLinksPage
import elea.android.ui.albums.AlbumMembersPage
import elea.android.ui.albums.AlbumPage
import elea.android.ui.albums.AlbumsPage
import elea.android.ui.albums.CriteriaPage
import elea.android.ui.albums.EditAlbumLinkPage
import elea.android.ui.albums.NewAlbumLinkPage
import elea.android.ui.albums.NewSmartAlbumPage
import elea.android.ui.albums.rememberAlbums
import elea.android.ui.backup.BackupFailedPage
import elea.android.ui.backup.BackupFoldersPage
import elea.android.ui.backup.BackupPage
import elea.android.ui.backup.BackupSetup
import elea.android.ui.backup.LocalBackup
import elea.android.ui.collections.CollectionsPage
import elea.android.ui.collections.LocalPins
import elea.android.ui.collections.PhotoCollectionPage
import elea.android.ui.collections.PinAction
import elea.android.ui.collections.rememberPins
import elea.android.ui.components.GlassGround
import elea.android.ui.components.LocalTabBarHeight
import elea.android.ui.components.TabItem
import elea.android.ui.guests.GuestsPage
import elea.android.ui.guests.rememberGuestDesk
import elea.android.ui.household.ContributionRulesPage
import elea.android.ui.household.NoticeTrashPage
import elea.android.ui.household.NoticesPage
import elea.android.ui.household.SharedLibraryPage
import elea.android.ui.household.rememberReceived
import elea.android.ui.household.rememberUnseen
import elea.android.ui.library.LibraryPage
import elea.android.ui.lock.Locked
import elea.android.ui.people.LocalFaces
import elea.android.ui.people.LocalOpenPerson
import elea.android.ui.people.PeoplePage
import elea.android.ui.people.PersonPage
import elea.android.ui.people.ReviewPage
import elea.android.ui.people.rememberFaces
import elea.android.ui.photos.CollectionPage
import elea.android.ui.photos.MemoryPage
import elea.android.ui.photos.PhotosTab
import elea.android.ui.photos.StoreTrouble
import elea.android.ui.photos.rememberPhotos
import elea.android.ui.photos.rememberShownLibraries
import elea.android.ui.places.PlacePage
import elea.android.ui.places.PlacesPage
import elea.android.ui.search.SearchTab
import elea.android.ui.search.rememberSearch
import elea.android.ui.settings.LicencePage
import elea.android.ui.settings.LicencesPage
import elea.android.ui.settings.SettingsPage
import elea.android.ui.signin.SignInFlow
import elea.android.ui.space.FreeSpacePage
import elea.android.ui.space.canFreeSpace
import elea.android.ui.theme.Motion
import elea.core.SessionState
import elea.media.MediaStoreIndex
import elea.media.mediaChanges
import elea.store.Library
import elea.store.Pin
import elea.store.TimelineView
import elea.store.networks
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

/** Shows the library, and in it the [opening] asked for, to who is signed in and the sign-in to everyone else. */
@Composable
fun AppRoot(
    app: EleaApp,
    opening: MutableStateFlow<Opening?>,
) {
    val session by app.session.state.collectAsStateWithLifecycle()
    GlassGround {
        Surface(color = MaterialTheme.colorScheme.background) {
            AnimatedContent(
                session,
                Modifier.fillMaxSize(),
                transitionSpec = { fadeIn(Motion.control()) togetherWith fadeOut(Motion.control()) },
                contentKey = {
                    when (it) {
                        SessionState.Starting -> "starting"
                        SessionState.SignedOut -> "signed-out"
                        is SessionState.Expired -> "expired"
                        is SessionState.SignedIn -> "signed-in-${it.me.id}"
                    }
                },
                label = "session",
            ) { state ->
                when (state) {
                    // Reading what is stored takes less than the start of the app; a spinner would only flash.
                    SessionState.Starting -> Box(Modifier.fillMaxSize())

                    SessionState.SignedOut -> SignInFlow(app, expired = null)

                    is SessionState.Expired -> SignInFlow(app, state)

                    is SessionState.SignedIn -> WithLibrary(app, state) { SignedInApp(app, state, it, opening) }
                }
            }
        }
    }
}

/** Shows [content] with the library of the [account] once it is open, and until the account is gone. */
@Composable
internal fun WithLibrary(
    app: EleaApp,
    account: SessionState.SignedIn,
    content: @Composable (Library) -> Unit,
) {
    val current by app.libraries.current.collectAsStateWithLifecycle()
    val fails by app.libraries.fails.collectAsStateWithLifecycle()
    // A closed one shows on while the page fades out.
    var library by remember { mutableStateOf<Library?>(null) }
    current?.let { if (it.userId == account.me.id) library = it }
    val shown = library
    if (shown != null) {
        content(shown)
    } else if (fails) {
        StoreTrouble()
    }
}

private enum class Tab(
    val route: Route,
    @StringRes val label: Int,
    @DrawableRes val icon: Int,
) {
    Photos(PhotosRoute, R.string.photos, R.drawable.lucide_images),
    Albums(AlbumsRoute, R.string.albums, R.drawable.lucide_square_library),
    Search(SearchRoute, R.string.search, R.drawable.lucide_search),
    Library(LibraryRoute, R.string.library, R.drawable.lucide_layers),
}

@Composable
private fun SignedInApp(
    app: EleaApp,
    account: SessionState.SignedIn,
    library: Library,
    opening: MutableStateFlow<Opening?>,
) {
    val controller = rememberNavController()
    val nav = remember(controller) { Nav(controller) }
    val entry by controller.currentBackStackEntryAsState()
    val current = Tab.entries.firstOrNull { entry?.destination?.hasRoute(it.route::class) == true }

    // The name of the server may have come to lead to the local network since the sign-in.
    val localNetwork = rememberLocalNetworkAccess()
    LaunchedEffect(account.api) { if (localNetwork.ensure(account.api.server)) app.backup.opened() }

    // Follows the server while the app is in front.
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(library, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { library.follow(networks(app)) }
    }

    // Only while it is in front: the user may have changed what it may see meanwhile, which a new look finds.
    LaunchedEffect(library, lifecycle) {
        val media = MediaStoreIndex(app)
        val folders = app.backup.settings.map { it.folders }
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            library.phone.follow(media, folders, mediaChanges(app), app.backup.revision, app.backup::hashes)
        }
    }

    // Behind a question of Android's the app is in front only for a moment, while a rotation builds it anew.
    LaunchedEffect(library, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            delay(QUESTION_GONE)
            library.space.returned(MediaStoreIndex(app))
        }
    }

    // Here, so that they stay in memory while another tab is open.
    val photos = rememberPhotos(library, TimelineView.LIBRARY, remembers = true)
    val shown = rememberShownLibraries(library)
    // Read here and not in the effect, which would not run again for it.
    val scope = shown.scope
    SideEffect { photos.scope = scope }
    LaunchedEffect(nav, photos, opening) {
        // There is nothing to open a page above before the first one is there.
        controller.currentBackStackEntryFlow.first()
        opening.filterNotNull().collect {
            opening.value = null
            when (it) {
                is Opening.Memory -> {
                    nav.openMemory(it.route)
                }

                is Opening.Photo -> {
                    nav.openPhotos()
                    photos.asked = it.key
                }
            }
        }
    }
    val albums = rememberAlbums(library)
    val search = rememberSearch(library)
    val faces = rememberFaces(library)
    val pins = rememberPins(library)
    val guests = rememberGuestDesk(library)
    val invitations by rememberReceived(library)
    val unseen by rememberUnseen(library)
    var covered by remember { mutableStateOf(false) }

    // The bar floats over the pages and takes no room from them, so nothing moves when it comes or goes.
    var barHeight by remember { mutableStateOf(0.dp) }
    val density = LocalDensity.current
    Locked(app.lock) {
        Box(Modifier.fillMaxSize()) {
            CompositionLocalProvider(
                LocalTabBarHeight provides barHeight,
                LocalBackup provides app.backup,
                LocalFaces provides faces,
                LocalPins provides pins,
                LocalOpenPerson provides nav::openPerson,
                LocalReminders provides app.reminders,
            ) {
                PageHost(controller, PhotosRoute, Tab.entries.map { it.route::class }) {
                    composable<PhotosRoute> { PhotosTab(photos, shown, nav, onCover = { covered = it }) }
                    composable<AlbumsRoute> { AlbumsPage(albums, nav) }
                    composable<AlbumRoute> { AlbumPage(albums, it.toRoute<AlbumRoute>().id, nav) }
                    composable<AlbumMembersRoute> {
                        AlbumMembersPage(albums, it.toRoute<AlbumMembersRoute>().album, nav)
                    }
                    composable<AlbumLinksRoute> { AlbumLinksPage(albums, it.toRoute<AlbumLinksRoute>().album, nav) }
                    composable<NewAlbumLinkRoute> {
                        NewAlbumLinkPage(albums, it.toRoute<NewAlbumLinkRoute>().album, nav)
                    }
                    composable<EditAlbumLinkRoute> {
                        val route = it.toRoute<EditAlbumLinkRoute>()
                        EditAlbumLinkPage(albums, route.album, route.link, nav)
                    }
                    composable<NewSmartAlbumRoute> { NewSmartAlbumPage(albums, nav) }
                    composable<SearchAsAlbumRoute> { NewSmartAlbumPage(albums, nav, search.query) }
                    composable<CriteriaRoute> { CriteriaPage(albums, it.toRoute<CriteriaRoute>().album, nav) }
                    composable<SearchRoute> { SearchTab(search, nav, onCover = { covered = it }) }
                    composable<LibraryRoute> { LibraryPage(library, account, nav) }
                    composable<FavouritesRoute> {
                        val title = stringResource(R.string.favourites)
                        CollectionPage(library, TimelineView.FAVOURITES, title, nav::back) {
                            PinAction(Pin.Favourites)
                        }
                    }
                    composable<ArchiveRoute> {
                        CollectionPage(library, TimelineView.ARCHIVE, stringResource(R.string.archive), nav::back)
                    }
                    composable<TrashRoute> {
                        CollectionPage(library, TimelineView.TRASH, stringResource(R.string.trash), nav::back)
                    }
                    composable<PlacesRoute> { PlacesPage(library, shown, nav) }
                    composable<PlaceRoute> { PlacePage(library, shown, it.toRoute<PlaceRoute>(), nav::back) }
                    composable<CollectionsRoute> { CollectionsPage(library, shown, nav) }
                    composable<CollectionRoute> {
                        PhotoCollectionPage(library, shown, it.toRoute<CollectionRoute>(), nav::back)
                    }
                    composable<PeopleRoute> { PeoplePage(library, shown, nav) }
                    composable<PersonRoute> { PersonPage(library, it.toRoute<PersonRoute>().id, nav::back) }
                    composable<PeopleReviewRoute> { ReviewPage(library, shown, nav) }
                    composable<MemoryRoute> { MemoryPage(library, it.toRoute<MemoryRoute>(), nav::back) }
                    composable<SharedLibraryRoute> { SharedLibraryPage(library, nav) }
                    composable<ContributionRulesRoute> { ContributionRulesPage(library, nav) }
                    composable<NoticesRoute> { NoticesPage(library, nav) }
                    composable<NoticeTrashRoute> {
                        NoticeTrashPage(library, it.toRoute<NoticeTrashRoute>().notice, nav)
                    }
                    composable<GuestsRoute> { GuestsPage(guests, library, nav::back) }
                    composable<SettingsRoute> { SettingsPage(app, account, nav) }
                    composable<BackupRoute> { BackupPage(app.backup, library, account, nav) }
                    composable<BackupSetupRoute> { BackupSetup(app.backup, nav) }
                    composable<BackupFoldersRoute> { BackupFoldersPage(app.backup, nav) }
                    composable<BackupFailedRoute> { BackupFailedPage(app.backup, nav) }
                    if (canFreeSpace) composable<FreeSpaceRoute> { FreeSpacePage(library, nav) }
                    composable<LicencesRoute> { LicencesPage(nav) }
                    composable<LicenceRoute> { LicencePage(it.toRoute<LicenceRoute>().licence, nav) }
                }
            }
            FloatingTabBar(
                Tab.entries.map {
                    TabItem(
                        stringResource(it.label),
                        it.icon,
                        news = if (it == Tab.Library) invitations.size + unseen else 0,
                    )
                },
                selected = current?.ordinal?.takeUnless { covered },
                onSelect = { nav.tab(Tab.entries[it].route, isOpen = it == current?.ordinal) },
                Modifier
                    .align(Alignment.BottomCenter)
                    .onSizeChanged { if (it.height > 0) barHeight = with(density) { it.height.toDp() } },
            )
        }
    }
}

/** How long the app has to be in front until a question of Android's is over, in milliseconds. */
private const val QUESTION_GONE = 500L
