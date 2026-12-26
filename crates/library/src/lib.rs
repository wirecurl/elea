//! The local photo library: a copy of an account on an Immich or Elea server in SQLite, kept up to date in the
//! background, with the images the UI needs cached on disk.
//!
//! The UI reads only local data. Everything that needs the network runs on the library's own
//! threads and reports back through [`Event`]s.

mod account;
mod albums;
mod backend;
mod changes;
mod contents;
mod corrections;
mod criteria;
mod edits;
mod elea;
mod error;
mod export;
mod household;
mod links;
mod map;
mod media;
mod members;
mod model;
mod people;
mod pins;
mod proxy;
mod runtime;
mod stay;
mod store;
mod sync;
mod texts;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use elea_editing::{CopiedColour, Presets};
use elea_immich::{Access, ApiKey, BucketFilter};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use uuid::Uuid;

pub use account::Secrets;
#[cfg(target_os = "linux")]
pub use account::SystemSecrets;
pub use contents::Recognised;
pub use criteria::{AlbumCriteria, CriteriaPreview, Criterion, RuleChoices, rule_dates, rule_days};
pub use edits::{EditStatus, EditSummary, Edited, Originals, Stylable, Styled, Styling};
pub use elea::browser::BrowserPages;
pub use elea_code_text::{Address, Piece, address_in, visible_pieces};
pub use elea_color::GrainPattern;
pub use elea_editing::{
    Channel, ColorPart, Darkroom, Development, Editor, EditorState, Finish, Fitting, FittingProblem, Grip, Ground,
    Image, Offer, Phrase, Preset, Ratio, Rect, Section, Setting, Sitting, Stage, StyleWords, Tilt, Version, Words,
    history_of,
};
pub use elea_immich::{AssetDetails, Location};
pub use elea_protocol::{
    Adjustments, AlbumRule, AssetCode, AssetKind, AssetTextLine, AssetTextWord, Collection as PhotoCollection,
    CollectionProgress, EditStyle, FacePlace, FoundIn, FoundPart, FoundRow, LinkAccess, MAX_TILT, PeopleMatch,
    PhotoContent, PhotoPoint, PictureSearch, PlaceNames, PresetNote, PresetNoteKind, Projection, ReadSoFar,
    Recognition, RecognitionState, RuleCamera, RuleDates, RuleSpan, RuleTime, RuleYear, SpanUnit, TimelineScope,
};
pub use error::{Error, ErrorKind, Result};
pub use model::{
    Account, AlbumChanged, AlbumEntry, AlbumLink, AlbumLinks, AlbumMember, AlbumOrder, AlbumRole, AlbumSharing,
    AlbumSummary, Alert, AlertSubject, AlikePeople, AssetOrigin, AssetRow, CaptureTimes, CityNames, CollectionSummary,
    Collections, Corrected, Correction, Details, Face, FaceChoice, FacePerson, FaceSuggestion, Found, FoundPlace,
    Household, ImageSize, Invitation, LibraryFilter, Member, MemoryKind, MemorySummary, Moment, Moved, NewAlbumLink,
    Notice, Notices, PeopleStatus, PeopleSuggestions, Person, PersonSummary, PhotoFaces, PhotoSearch, Pin,
    PlaceSummary, Queue, Rendition, RulePlace, Scope, ServerKind, SharedAlbum, SharedLibrary, SharingRule, Shortage,
    StackMember, SuggestedFaces, Whereabouts, Whose, collection_key, collection_with, flags,
};

pub use people::PeopleUndo;
pub use texts::{SheetLink, Spot, Strip, TextSheet};

use account::AccountFile;
use albums::Albums;
use backend::{Backend, Download, elea_id};
use changes::{Answered, Change, Request};
use media::{MediaCache, MediaKind};
use proxy::{Proxy, Video};
use runtime::Runtime;
use stay::Stay;
use store::{Collection, FacePicture, Store};

/// Disk space for cached thumbnails and previews.
const MEDIA_CACHE_LIMIT: u64 = 4 << 30;

/// The longest wait before a change that could not be sent is tried again.
const MAX_RETRY_DELAY: Duration = Duration::from_secs(300);

/// The most assets an Elea command names; larger changes are queued in parts.
const MAX_COMMAND_ASSETS: usize = 1000;

/// The codecs a player decodes, as the Elea API names them, until the app names its own.
const DEFAULT_CODECS: &str = "h264,aac";
/// How many matches a search on an Elea server keeps; the server answers at most 500.
const SEARCH_RESULTS: u32 = 250;

const OPENSTREETMAP_TILES: &str = "https://tile.openstreetmap.org/";

/// Where the library keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    /// The store and the account settings.
    pub data: PathBuf,
    /// Cached images; may be deleted at any time.
    pub cache: PathBuf,
}

/// What the library tells the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The store changed; timelines and lists should be read again.
    Changed,
    RefreshStarted,
    RefreshFinished,
    /// Why the refresh failed, and the details for the curious.
    RefreshFailed(ErrorKind, String),
    /// Signed in, signed out, the server signed the install out, or the account settings changed.
    AccountChanged,
    /// Changes were queued or reached the server, or something holds them up; see [`Library::queue`].
    QueueChanged,
    /// The server rejected a change and the library undid it: why, and the details.
    ChangeFailed(ErrorKind, String),
    /// The server took edits but for so many photos, which show as it has them: they are gone, in the trash or, for a
    /// style, not ready there.
    LeftOut(usize),
    /// What is in an album that was opened was read from the server, or why it could not be, and the details; see
    /// [`Library::open_album`].
    AlbumRead(String, Option<(ErrorKind, String)>),
    /// The notices or their settings changed; see [`Library::notices`].
    NoticesChanged,
    /// The invitations into the shared library or the rules for sharing changed; see [`Library::household`]. Its
    /// members come with [`Event::Changed`].
    SharingChanged,
    /// The user has other presets than before; see [`Library::offers`].
    PresetsChanged,
}

/// Receives [`Event`]s on one of the library's threads.
pub type EventSink = Box<dyn Fn(Event) + Send + Sync>;

/// The library of the signed-in account. Dropping it ends its events: work still running in the background, such as a
/// refresh, finishes without reporting to whoever received them.
pub struct Library {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library").field("paths", &self.inner.paths).finish_non_exhaustive()
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.inner.events.close();
    }
}

/// Hands events to the [`EventSink`] until the library is dropped.
struct Events(RwLock<Option<EventSink>>);

impl Events {
    fn send(&self, event: Event) {
        if let Some(sink) = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            sink(event);
        }
    }

    /// Waits for events being handed over, so none reaches the sink once this returns.
    fn close(&self) {
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    }
}

/// Whether a refresh runs. One value for both questions, so that asking just as one ends is never missed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Refreshing {
    #[default]
    No,
    Yes,
    /// Another was asked for meanwhile; it runs when this one is done, so no change is missed.
    Again,
}

impl Refreshing {
    /// Asks for a refresh; says whether the caller has to start it.
    fn ask(&mut self) -> bool {
        let starts = *self == Self::No;
        *self = if starts { Self::Yes } else { Self::Again };
        starts
    }

    /// Ends the refresh that runs; says whether another was asked for.
    fn end(&mut self) -> bool {
        std::mem::take(self) == Self::Again
    }
}

struct Inner {
    runtime: Runtime,
    store: Store,
    media: MediaCache,
    albums: Arc<Albums>,
    paths: Paths,
    secrets: Box<dyn Secrets>,
    events: Events,
    session: RwLock<Option<Session>>,
    refreshing: Mutex<Refreshing>,
    /// How many refreshes have ended.
    refreshed: tokio::sync::watch::Sender<u64>,
    /// Which libraries timelines show.
    filter: Mutex<LibraryFilter>,
    /// The codecs the app's player decodes, comma-separated as the Elea API names them.
    codecs: Mutex<String>,
    developed: Mutex<edits::Developed>,
    /// The light and colour of a photo, for others.
    copied: Mutex<Option<CopiedColour>>,
    /// Once they were read from the store.
    presets: Mutex<Option<Arc<Presets>>>,
    /// Counts the questions for the presets, so an answer that comes late cannot undo a newer one.
    presets_asked: AtomicU64,
    /// The latest of them whose answer was kept.
    presets_kept: Mutex<u64>,
    /// Follows the change events of an Elea server.
    follower: Mutex<Option<JoinHandle<()>>>,
    proxy: tokio::sync::OnceCell<Proxy>,
    /// Wakes the task that sends changes.
    wake: Arc<Notify>,
    /// Cancels the sign-in through the browser that waits.
    browser_sign_in: Mutex<Option<Arc<Notify>>>,
    /// Why the oldest change could not be sent yet.
    held_up: Mutex<Option<(ErrorKind, String)>>,
    notices: Mutex<HeldNotices>,
}

/// What the Elea server keeps for the user outside the sync, once fetched.
#[derive(Debug, Default)]
struct HeldNotices {
    current: Option<elea::notices::Notices>,
    sharing: Option<elea::sharing::Sharing>,
    /// Moves on with each change the user makes, so what was read before it cannot undo it.
    epoch: u64,
}

#[derive(Debug, Clone)]
struct Session {
    backend: Backend,
    file: AccountFile,
    stay: Stay,
}

impl Library {
    /// Opens the store in `paths` and restores the saved account without touching the network.
    pub fn open(paths: Paths, secrets: Box<dyn Secrets>, events: EventSink) -> Result<Self> {
        std::fs::create_dir_all(&paths.data)?;
        std::fs::create_dir_all(&paths.cache)?;
        let runtime = Runtime::new()?;
        let store = Store::open(&paths.data.join("library.sqlite3"))?;
        let media = MediaCache::open(paths.cache.join("media"), MEDIA_CACHE_LIMIT)?;

        let session = match AccountFile::load(&account_path(&paths))? {
            Some(file) => match secrets.load(&file.secret_name())? {
                Some(secret) => {
                    Some(Session { backend: Backend::connect(&file, &secret)?, file, stay: Stay::default() })
                }
                None => None,
            },
            None => None,
        };
        let inner = Inner {
            runtime,
            store,
            media,
            albums: Arc::default(),
            paths,
            secrets,
            events: Events(RwLock::new(Some(events))),
            session: RwLock::new(session),
            refreshing: Mutex::default(),
            refreshed: tokio::sync::watch::Sender::new(0),
            filter: Mutex::new(LibraryFilter::All),
            codecs: Mutex::new(DEFAULT_CODECS.to_owned()),
            developed: Mutex::default(),
            copied: Mutex::default(),
            presets: Mutex::default(),
            presets_asked: AtomicU64::default(),
            presets_kept: Mutex::default(),
            follower: Mutex::new(None),
            proxy: tokio::sync::OnceCell::new(),
            wake: Arc::new(Notify::new()),
            browser_sign_in: Mutex::new(None),
            held_up: Mutex::new(None),
            notices: Mutex::new(HeldNotices::default()),
        };
        // Left by an app that ended before it could.
        inner.drop_unseen_pictures()?;
        let inner = Arc::new(inner);
        start_sending(&inner);
        albums::start_reading(&inner);
        follow(&inner);
        Ok(Self { inner })
    }

    #[must_use]
    pub fn account(&self) -> Option<Account> {
        self.session().map(|session| session.file.account())
    }

    /// Checks the Immich server and the key, then makes this the account of the library. Signing in to a different
    /// account replaces the local copy.
    pub fn sign_in(&self, server: &str, api_key: &str, read_only: bool) -> Result<Account> {
        let base = elea_immich::parse_server_address(server)?;
        let access = if read_only { Access::ReadOnly } else { Access::ReadWrite };
        let client = elea_immich::Client::new(base.clone(), ApiKey::new(api_key)?, access)?;
        let (user, features) = self.inner.runtime.block_on(async {
            client.version().await?;
            tokio::try_join!(client.current_user(), client.features())
        })?;
        let file = AccountFile::immich(base.to_string(), user, features, read_only);
        self.adopt(Session { backend: Backend::Immich(client), file, stay: Stay::default() }, api_key)
    }

    /// Signs this install in to an Elea server with the user's password and makes it the account of the library. The
    /// server gives the install a device token, which is kept in the secrets, never the password. Signing in to a
    /// different account replaces the local copy; signing in again after the server signed the install out keeps it.
    pub fn sign_in_elea(&self, server: &str, username: &str, password: &str, device_name: &str) -> Result<Account> {
        let base = elea_immich::parse_server_address(server)?;
        let (session, token) = self.inner.runtime.block_on(async {
            let device = elea::Client::create_device(&base, username.trim(), password, device_name).await?;
            elea_session(&base, device).await
        })?;
        self.adopt(session, &token)
    }

    /// Signs this install in to an Elea server through the system browser, where the user signs in and approves it,
    /// and makes it the account of the library like [`Library::sign_in_elea`]. `open` gets the page to show in the
    /// browser; the browser lands on a page of the app that says `pages`. Waits up to ten minutes for the browser
    /// unless [`Library::cancel_browser_sign_in`] ends it. Blocks; call it from a worker thread.
    pub fn sign_in_elea_with_browser(
        &self,
        server: &str,
        device_name: &str,
        pages: &BrowserPages,
        open: impl FnOnce(&str),
    ) -> Result<Account> {
        let base = elea_immich::parse_server_address(server)?;
        let cancel = Arc::new(Notify::new());
        *lock(&self.inner.browser_sign_in) = Some(Arc::clone(&cancel));
        let signed_in = self.inner.runtime.block_on(async {
            let loopback = elea::browser::Loopback::bind().await?;
            let verifier = elea::browser::secret()?;
            let state = elea::browser::secret()?;
            let start = elea_protocol::AppSignInStart {
                redirect_uri: loopback.redirect_uri().to_owned(),
                state: state.clone(),
                code_challenge: elea::browser::challenge(&verifier),
                device_name: device_name.to_owned(),
                platform: elea_protocol::DevicePlatform::Linux,
            };
            let started = elea::Client::start_app_sign_in(&base, &start).await?;
            // Without a public URL the server names the page relative to the address the app knows.
            let page = base
                .join(&started.url)
                .ok()
                .filter(|page| matches!(page.scheme(), "http" | "https"))
                .ok_or_else(|| elea::Error::Malformed(format!("not a page to open: {}", started.url)))?;
            open(page.as_str());
            let code = loopback.wait(&state, pages, elea::browser::TIMEOUT, &cancel).await?;
            let device = elea::Client::create_device_from_code(&base, &code, &verifier).await?;
            elea_session(&base, device).await
        });
        let mut current = lock(&self.inner.browser_sign_in);
        if current.as_ref().is_some_and(|current| Arc::ptr_eq(current, &cancel)) {
            *current = None;
        }
        drop(current);
        let (session, token) = signed_in?;
        self.adopt(session, &token)
    }

    /// Ends the sign-in through the browser that waits; it fails with [`ErrorKind::Cancelled`].
    pub fn cancel_browser_sign_in(&self) {
        if let Some(cancel) = lock(&self.inner.browser_sign_in).as_ref() {
            cancel.notify_one();
        }
    }

    /// Makes `session` the account of the library, with `secret` kept for it.
    fn adopt(&self, mut session: Session, secret: &str) -> Result<Account> {
        // Also of an account whose secret was gone when the library opened, so that nobody seemed signed in.
        if let Some(previous) = AccountFile::load(&account_path(&self.inner.paths))? {
            if previous.secret_name() == session.file.secret_name() {
                if let Some(current) = self.session() {
                    session.stay = current.stay;
                }
            } else {
                self.end_session();
                self.inner.store.clear()?;
                self.inner.media.clear()?;
                self.inner.secrets.delete(&previous.secret_name())?;
            }
        }
        let file = &session.file;
        self.inner.secrets.save(&file.secret_name(), secret)?;
        file.save(&account_path(&self.inner.paths))?;
        let account = file.account();
        *self.inner.session.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session);
        forget_notices(&self.inner);
        self.inner.forget_colours();
        self.inner.events.send(Event::AccountChanged);
        self.inner.events.send(Event::QueueChanged);
        follow(&self.inner);
        self.inner.wake.notify_one();
        self.refresh();
        Ok(account)
    }

    /// Takes the account from the library, so that nothing begins for it any more and nothing that began is kept.
    fn end_session(&self) -> Option<Session> {
        let session = self.inner.session.write().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(session) = &session {
            session.stay.end();
        }
        session
    }

    /// Forgets the account, its secret and the local copy of its library, with the changes that have not reached
    /// the server. On an Elea server the install's device is signed out first, which needs the server; one that
    /// signed the install out already needs nothing. Blocks; call it from a worker thread.
    pub fn sign_out(&self) -> Result<()> {
        if let Some(Session { backend: Backend::Elea(client), file, .. }) = self.session()
            && let (Some(device), false) = (file.device_id, file.expired)
        {
            match self.inner.runtime.block_on(client.revoke_device(device)) {
                // Signed out already, or revoked from another client.
                Ok(()) | Err(elea::Error::SignedOut | elea::Error::Api { status: 404, .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        stop_following(&self.inner);
        if let Some(previous) = self.end_session() {
            self.inner.secrets.delete(&previous.file.secret_name())?;
        }
        AccountFile::remove(&account_path(&self.inner.paths))?;
        self.inner.store.clear()?;
        self.inner.media.clear()?;
        *lock(&self.inner.held_up) = None;
        // A change on its way right now may still be held up; woken, the queue sees that it no longer is.
        self.inner.wake.notify_one();
        *lock(&self.inner.filter) = LibraryFilter::All;
        forget_notices(&self.inner);
        self.inner.forget_colours();
        self.inner.events.send(Event::AccountChanged);
        self.inner.events.send(Event::Changed);
        self.inner.events.send(Event::QueueChanged);
        Ok(())
    }

    /// Reads the library from the server in the background. Does nothing while a refresh runs or
    /// when no account is signed in.
    pub fn refresh(&self) {
        refresh(&self.inner);
    }

    /// Fetches which assets belong to an album or person in the background. An Elea server sends both with the sync,
    /// so there it does nothing.
    pub fn refresh_members(&self, scope: &Scope) {
        let (filter, id) = match scope {
            Scope::Album(id) => (BucketFilter { album_id: Some(id.clone()), ..BucketFilter::default() }, id.clone()),
            Scope::Person(id) => (BucketFilter { person_id: Some(id.clone()), ..BucketFilter::default() }, id.clone()),
            _ => return,
        };
        let Some(Session { backend: Backend::Immich(client), stay, .. }) = self.inner.live_session() else { return };
        let inner = Arc::clone(&self.inner);
        let is_album = matches!(scope, Scope::Album(_));
        self.inner.runtime.spawn(async move {
            let fetched = sync::asset_ids(&client, filter).await;
            let kept = stay.keep(|| {
                let collection = if is_album { Collection::Album(&id) } else { Collection::Person(&id) };
                inner.store.set_members(collection, &fetched?, jiff::Timestamp::now().as_second())
            });
            let Some(result) = kept else { return };
            match result {
                Ok(()) => inner.events.send(Event::Changed),
                Err(error) => inner.events.send(Event::RefreshFailed(error.kind(), error.to_string())),
            }
        });
    }

    /// The assets of `scope` in display order, from the libraries [`Library::set_library_filter`] chose; a notice's
    /// from either.
    pub fn timeline(&self, scope: &Scope) -> Result<Vec<AssetRow>> {
        if let Scope::Notice(id) = scope {
            let ids = lock(&self.inner.notices)
                .current
                .as_ref()
                .and_then(|held| held.entries.iter().find(|notice| notice.id.to_string() == *id))
                .map(|notice| notice.asset_ids.clone())
                .unwrap_or_default();
            return self.inner.store.trashed_among(&ids);
        }
        let filter = *lock(&self.inner.filter);
        match scope {
            Scope::Memory(id) if self.remembers() => self.inner.store.memory(id, filter),
            _ => self.inner.store.timeline(scope, filter, jiff::Timestamp::now().as_second()),
        }
    }

    /// The photos `scope` shows of the stack of an asset, the earliest first; empty when it shows the asset on its own.
    pub fn stack(&self, scope: &Scope, key: i64) -> Result<Vec<StackMember>> {
        let filter = *lock(&self.inner.filter);
        self.inner.store.stack(scope, filter, key, jiff::Timestamp::now().as_second())
    }

    /// The assets with `keys` and what else `scope` shows of their stacks, for what a user does to a stack as a whole.
    pub fn with_stacks(&self, scope: &Scope, keys: &[i64]) -> Result<Vec<i64>> {
        let filter = *lock(&self.inner.filter);
        self.inner.store.with_stacks(scope, filter, keys, jiff::Timestamp::now().as_second())
    }

    /// The notices of an Elea account as the server last sent them, with the assets of each the library holds in the
    /// trash; none on Immich, which has no notices, and none until the first refresh reached the server.
    pub fn notices(&self) -> Result<Notices> {
        let Some(held) = lock(&self.inner.notices).current.clone() else { return Ok(Notices::default()) };
        let entries = held
            .entries
            .into_iter()
            .map(|notice| {
                Ok(Notice {
                    id: notice.id.to_string(),
                    trashed: self.inner.store.trashed_keys(&notice.asset_ids)?,
                    previews: self.inner.store.trashed_keys(&notice.previews)?,
                    trashed_by: notice.trashed_by,
                    updated_at: notice.updated_at,
                    seen: notice.seen,
                    count: notice.count,
                    deleted: notice.deleted,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let seen = entries.iter().map(|notice| notice.seen).chain(held.alerts.iter().map(|alert| alert.seen));
        let seen = seen.chain(held.albums.iter().map(|album| album.seen));
        let unseen = u32::try_from(seen.filter(|seen| !seen).count()).unwrap_or(u32::MAX);
        Ok(Notices { alerts: held.alerts, albums: held.albums, unseen, entries, trashed: Some(held.trashed) })
    }

    /// Marks a notice, an alert or that an album was shared as seen on the server. Blocks; call it from a worker thread.
    pub fn mark_notice_seen(&self, id: &str) -> Result<()> {
        let Backend::Elea(client) = self.backend()? else { return Err(Error::Unsupported) };
        let id = Uuid::parse_str(id).map_err(|_| Error::UnknownNotice)?;
        let marked = self.inner.runtime.block_on(client.mark_notices_seen(&[id]));
        let shown = id.to_string();
        // An alert goes by itself, perhaps just before this.
        let solved = marked.as_ref().is_err_and(|error| error.code() == Some(elea::code::NOTICE_NOT_FOUND))
            && lock(&self.inner.notices)
                .current
                .as_ref()
                .is_some_and(|held| held.alerts.iter().any(|alert| alert.id == shown));
        if !solved {
            self.inner.noting(&client, marked)?;
        }
        let mut held = lock(&self.inner.notices);
        held.epoch += 1;
        if let Some(current) = held.current.as_mut() {
            if solved {
                current.alerts.retain(|alert| alert.id != shown);
            } else if let Some(alert) = current.alerts.iter_mut().find(|alert| alert.id == shown) {
                alert.seen = true;
            } else if let Some(album) = current.albums.iter_mut().find(|album| album.id == shown) {
                album.seen = true;
            } else if let Some(notice) = current.entries.iter_mut().find(|notice| notice.id == id) {
                notice.seen = true;
            }
        }
        drop(held);
        self.inner.events.send(Event::NoticesChanged);
        Ok(())
    }

    /// Says that a device of the user is no longer used for backups, which ends the alert that it is silent. Blocks; call
    /// it from a worker thread.
    pub fn retire_device(&self, id: &str) -> Result<()> {
        let session = self.live_session()?;
        let Backend::Elea(client) = &session.backend else { return Err(Error::Unsupported) };
        let id = Uuid::parse_str(id).map_err(|_| Error::UnknownNotice)?;
        let fetched = self.inner.runtime.block_on(async {
            match client.set_device_use(id, elea_protocol::DeviceUse { unused: true }).await {
                // Signed out meanwhile, which ends the alert as well.
                Err(error) if error.code() == Some(elea::code::DEVICE_NOT_FOUND) => {}
                told => told?,
            }
            let epoch = advance_notices(&self.inner);
            Ok::<_, elea::Error>((epoch, elea::notices::fetch(client).await?))
        });
        let (epoch, notices) = self.inner.noting(client, fetched)?;
        keep_notices(&self.inner, &session.stay, epoch, notices);
        Ok(())
    }

    /// Turns the notices about trashed assets on or off for every client of the user. Off marks the open ones seen;
    /// on tells of what happens from then on. Blocks; call it from a worker thread.
    pub fn set_trash_notices(&self, on: bool) -> Result<()> {
        let session = self.live_session()?;
        let Backend::Elea(client) = &session.backend else { return Err(Error::Unsupported) };
        let fetched = self.inner.runtime.block_on(async {
            client.set_notice_settings(elea_protocol::NoticeSettings { trashed: on }).await?;
            let epoch = advance_notices(&self.inner);
            Ok::<_, elea::Error>((epoch, elea::notices::fetch(client).await?))
        });
        let (epoch, notices) = self.inner.noting(client, fetched)?;
        keep_notices(&self.inner, &session.stay, epoch, notices);
        Ok(())
    }

    #[must_use]
    pub fn library_filter(&self) -> LibraryFilter {
        *lock(&self.inner.filter)
    }

    /// Chooses which libraries timelines show; they are read again after [`Event::Changed`].
    pub fn set_library_filter(&self, filter: LibraryFilter) {
        let changed = std::mem::replace(&mut *lock(&self.inner.filter), filter) != filter;
        if changed {
            self.inner.events.send(Event::Changed);
        }
    }

    /// Whether the user is a member of a shared library, so there is a choice of libraries to show.
    pub fn has_shared_library(&self) -> Result<bool> {
        self.inner.store.has_shared_library()
    }

    /// Which library an asset is in and who added it; `None` on Immich, which has neither.
    pub fn origin(&self, key: i64) -> Result<Option<AssetOrigin>> {
        self.inner.store.origin(key)
    }

    /// Names the codecs the app's player decodes, comma-separated from `h264`, `hevc`, `vp9`, `av1`, `aac`, `mp3`
    /// and `opus`; an Elea server transcodes videos in others. Unknown names are left out.
    pub fn set_video_codecs(&self, codecs: &str) {
        const KNOWN: [&str; 7] = ["h264", "hevc", "vp9", "av1", "aac", "mp3", "opus"];
        let known: Vec<&str> = codecs.split(',').map(str::trim).filter(|codec| KNOWN.contains(codec)).collect();
        *lock(&self.inner.codecs) = known.join(",");
    }

    pub fn albums(&self) -> Result<Vec<AlbumSummary>> {
        self.inner.store.albums()
    }

    pub fn album_order(&self, id: &str) -> Result<AlbumOrder> {
        self.inner.store.album_order(id)
    }

    /// Has this computer show an album of an Elea account in another order, which is no change to the album. Those of
    /// Immich stay in the order it shows them in.
    pub fn set_album_order(&self, id: &str, order: AlbumOrder) -> Result<()> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.kind != ServerKind::Elea {
            return Err(Error::Unsupported);
        }
        session.stay.keep(|| self.inner.store.set_album_order(id, order)).ok_or(Error::SignedOut)??;
        self.inner.events.send(Event::Changed);
        if order == AlbumOrder::Added {
            // Which of the photos came last is known only once an album is shown by that.
            self.read_album(id);
        }
        Ok(())
    }

    /// The people of the libraries [`Library::set_library_filter`] chose, favourites first, then those with a name.
    pub fn people(&self) -> Result<Vec<PersonSummary>> {
        self.inner.store.people(*lock(&self.inner.filter))
    }

    /// The cities of what the timeline shows from the libraries [`Library::set_library_filter`] chose.
    pub fn places(&self) -> Result<Vec<PlaceSummary>> {
        self.inner.store.places(*lock(&self.inner.filter))
    }

    /// The collections of what the timeline shows from the libraries [`Library::set_library_filter`] chose, of an Elea
    /// account. Takes a moment in a large library; call it from a worker thread.
    pub fn collections(&self) -> Result<Collections> {
        self.inner.store.collections(self.library_filter(), jiff::Timestamp::now().as_second())
    }

    /// Of an Elea account the memories of today, computed from the libraries [`Library::set_library_filter`] chose; of
    /// Immich those the server put together that are due today or earlier.
    pub fn memories(&self) -> Result<Vec<MemorySummary>> {
        if self.remembers() {
            return self.memories_of(jiff::ZonedDateTime::now().date());
        }
        self.inner.store.memories(jiff::Timestamp::now().as_second())
    }

    fn memories_of(&self, day: jiff::civil::Date) -> Result<Vec<MemorySummary>> {
        self.inner.store.memories_of(day, *lock(&self.inner.filter))
    }

    /// Whether the account's memories are computed here.
    fn remembers(&self) -> bool {
        self.session().is_some_and(|session| matches!(session.backend, Backend::Elea(_)))
    }

    /// The faces in an asset, from left to right; none on Immich, which names the people with [`Library::details`].
    pub fn faces(&self, key: i64) -> Result<PhotoFaces> {
        self.inner.store.faces_in(key)
    }

    /// Changes when the picture of a face does, so one of another version is stale.
    pub fn face_version(&self, id: &str) -> Result<u32> {
        Ok(self.inner.store.face_picture(id)?.map_or(0, |face| face.version))
    }

    /// The picture of a face, by its id on an Elea server and by that of the person on Immich, from the cache or the
    /// server; cut out of the photo here while the server has not said yet that the face is there. Blocks; call it from
    /// a worker thread.
    pub fn face(&self, id: &str) -> Result<Image> {
        let picture = self.inner.store.face_picture(id)?;
        if let Some(FacePicture { key, place, is_only_here: true, .. }) = picture {
            return media::cut_out(self.image(key, ImageSize::Full)?.image, place);
        }
        let version = picture.map(|picture| picture.version);
        let bytes = if let Some(bytes) = self.inner.media.read(MediaKind::Face, id, version)? {
            bytes
        } else {
            let session = self.live_session()?;
            let bytes = match &session.backend {
                Backend::Immich(client) => self.inner.runtime.block_on(client.person_thumbnail(id))?,
                Backend::Elea(client) => {
                    let fetched = self.inner.runtime.block_on(client.face(elea_id(id)?));
                    self.inner.noting(client, fetched)?
                }
            };
            self.keep_media(&session, MediaKind::Face, id, version, bytes)?
        };
        media::decode(&bytes, None)
    }

    /// The profile picture of the signed-in user, from the cache or the server. Blocks; call it
    /// from a worker thread.
    pub fn picture(&self) -> Result<Image> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.picture.is_none() {
            return Err(Error::NoPicture);
        }
        let user_id = &session.file.user_id;
        let bytes = if let Some(bytes) = self.inner.media.read(MediaKind::Picture, user_id, None)? {
            bytes
        } else {
            let Backend::Immich(client) = &session.backend else { return Err(Error::NoPicture) };
            let bytes = self.inner.runtime.block_on(client.profile_picture(user_id))?;
            self.keep_media(&session, MediaKind::Picture, user_id, None, bytes)?
        };
        media::decode(&bytes, None)
    }

    pub fn asset_id(&self, key: i64) -> Result<String> {
        self.inner.store.asset_id(key)?.ok_or(Error::UnknownAsset)
    }

    /// The city where the asset was taken, if the server could name it.
    pub fn place(&self, key: i64) -> Result<Option<CityNames>> {
        self.inner.store.place(key)
    }

    /// What the server knows about an asset beyond the timeline: camera, exposure, file and the
    /// people in it, with a description that has not reached the server yet. Blocks; call it from
    /// a worker thread.
    pub fn details(&self, key: i64) -> Result<Details> {
        let id = self.asset_id(key)?;
        let mut details = match self.backend()? {
            Backend::Immich(client) => {
                let asset = self.inner.runtime.block_on(client.asset(&id))?;
                Details {
                    asset,
                    german_place: None,
                    suggestions: Vec::new(),
                    drawn: Vec::new(),
                    original_time: None,
                    original_location: None,
                }
            }
            Backend::Elea(client) => {
                let asset = self.inner.runtime.block_on(client.asset(elea_id(&id)?));
                elea_details(self.inner.noting(&client, asset)?, &self.inner.store.answered()?)
            }
        };
        if let Some(description) = self.inner.store.pending_description(&id)? {
            details.asset.description = Some(description).filter(|text| !text.trim().is_empty());
        }
        Ok(details)
    }

    /// Changes on their way to the server.
    pub fn queue(&self) -> Result<Queue> {
        Ok(Queue { pending: self.inner.store.pending_changes()?, held_up: lock(&self.inner.held_up).clone() })
    }

    pub fn set_favorite(&self, keys: &[i64], favorite: bool) -> Result<()> {
        self.change_assets(keys, |ids| Change::Favorite { ids, favorite })
    }

    /// Moves assets to the archive, or back to the timeline.
    pub fn set_archived(&self, keys: &[i64], archived: bool) -> Result<()> {
        self.change_assets(keys, |ids| Change::Archive { ids, archived })
    }

    pub fn trash(&self, keys: &[i64]) -> Result<()> {
        self.change_assets(keys, |ids| Change::Trash { ids })
    }

    pub fn restore(&self, keys: &[i64]) -> Result<()> {
        self.change_assets(keys, |ids| Change::Restore { ids })
    }

    /// Deletes assets for good. Only for an action the user confirmed.
    pub fn delete_permanently(&self, keys: &[i64]) -> Result<()> {
        self.change_assets(keys, |ids| Change::Delete { ids })
    }

    /// Deletes everything in the trash for good that the user may delete, as the library shows it now; what lands
    /// in the trash later stays. Only for an action the user confirmed.
    pub fn empty_trash(&self) -> Result<()> {
        self.enqueue(|session| Ok(Change::Delete { ids: self.inner.store.trashed_ids(&session.file.user_id)? }))
    }

    /// Gives an asset a description; an empty one removes it.
    pub fn set_description(&self, key: i64, description: &str) -> Result<()> {
        self.enqueue(|_| Ok(Change::Describe { id: self.asset_id(key)?, description: description.to_owned() }))
    }

    /// Shows the stack of an asset as this one, for everyone who sees the library.
    pub fn set_key_photo(&self, key: i64) -> Result<()> {
        if self.session().is_some_and(|session| session.file.kind != ServerKind::Elea) {
            return Err(Error::Unsupported);
        }
        self.enqueue(|_| Ok(Change::KeyPhoto { id: self.asset_id(key)? }))
    }

    /// Moves assets into the shared library, or back into the user's personal one: all of them or, when one cannot be
    /// moved, none. Those there already stay as they are.
    pub fn move_to_library(&self, keys: &[i64], shared: bool) -> Result<Moved> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.kind != ServerKind::Elea {
            return Err(Error::Unsupported);
        }
        let queue = || self.inner.store.enqueue_move(keys, shared, &session.file.user_id, MAX_COMMAND_ASSETS);
        let moved = session.stay.keep(queue).ok_or(Error::SignedOut)??;
        if !moved.keys.is_empty() {
            self.queued();
        }
        Ok(moved)
    }

    /// Which libraries the assets are in; none on Immich, which has no libraries.
    pub fn whereabouts(&self, keys: &[i64]) -> Result<Whereabouts> {
        let session = self.session().ok_or(Error::SignedOut)?;
        self.inner.store.whereabouts(keys, &session.file.user_id)
    }

    /// Assets that left the library since the keys were read are left out.
    fn change_assets(&self, keys: &[i64], change: impl FnOnce(Vec<String>) -> Change) -> Result<()> {
        self.enqueue(|_| Ok(change(self.inner.store.asset_ids(keys)?)))
    }

    /// Applies a change to the store and queues it for the server. Refused for read-only accounts. For an Elea
    /// server it is queued in parts the size of a command.
    fn enqueue(&self, change: impl FnOnce(&Session) -> Result<Change>) -> Result<()> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.read_only {
            return Err(elea_immich::Error::ReadOnly.into());
        }
        let queue = || {
            let change = change(&session)?;
            if change.is_empty() {
                return Ok(false);
            }
            let changes = match session.file.kind {
                ServerKind::Immich => vec![change],
                ServerKind::Elea => change.split(MAX_COMMAND_ASSETS),
            };
            self.inner.store.enqueue(&changes)?;
            Ok::<_, Error>(true)
        };
        if session.stay.keep(queue).ok_or(Error::SignedOut)?? {
            self.queued();
        }
        Ok(())
    }

    /// Shows what was queued and has it sent.
    fn queued(&self) {
        self.inner.events.send(Event::Changed);
        self.inner.events.send(Event::QueueChanged);
        self.inner.wake.notify_one();
    }

    /// Saves the original file of an asset in `directory` under its original name, numbered when
    /// that name is taken, and returns where it went. Blocks; call it from a worker thread.
    pub fn export_original(&self, key: i64, directory: &Path) -> Result<PathBuf> {
        if let Some(seen) = self.inner.store.seen_asset(key)? {
            return self.export_seen(&seen, directory);
        }
        let id = self.asset_id(key)?;
        let backend = self.backend()?;
        let exported = self.inner.runtime.block_on(async {
            // The original of an Elea asset is its primary resource.
            let (name, resource) = match &backend {
                Backend::Immich(client) => (client.asset(&id).await?.file_name, None),
                Backend::Elea(client) => {
                    let asset = client.asset(elea_id(&id)?).await?;
                    let primary = asset.resources.into_iter().find(|resource| resource.id == asset.primary_resource_id);
                    let name = primary.and_then(|resource| resource.original_filename).unwrap_or_default();
                    (name, Some((asset.id, asset.primary_resource_id)))
                }
            };
            let download = async {
                match (&backend, resource) {
                    (Backend::Elea(client), Some((asset, resource))) => {
                        Ok(Download::Elea(client.original(asset, resource).await?))
                    }
                    (Backend::Immich(client), _) => Ok(Download::Immich(client.original(&id).await?)),
                    (Backend::Elea(_), None) => Err(Error::UnknownAsset),
                }
            };
            export::save(directory, &export::file_name(&name, &id), download).await
        });
        match &backend {
            Backend::Immich(_) => exported,
            Backend::Elea(client) => self.inner.noting(client, exported),
        }
    }

    /// Asks the server for the assets of the [`PhotoSearch`] with an `id` and keeps which they are for
    /// [`Scope::Search`]. `language` is the ISO 639-1 code of its text. Blocks; call it from a
    /// worker thread.
    pub fn search(&self, id: &str, language: &str) -> Result<Found> {
        let PhotoSearch { text, collection } = PhotoSearch::with_id(id);
        let session = self.live_session()?;
        let (ids, texts, pictures) = match &session.backend {
            Backend::Immich(client) => {
                let ids = self.inner.runtime.block_on(client.smart_search(&text, language))?;
                (ids, Vec::new(), PictureSearch::Searched)
            }
            // The server's model reads the query in any language.
            Backend::Elea(client) => {
                let found = self.inner.runtime.block_on(client.search(&text, collection, SEARCH_RESULTS))?;
                let ids: Vec<String> = found.assets.into_iter().map(|asset| asset.id.to_string()).collect();
                (ids, found.texts, found.pictures)
            }
        };
        let now = jiff::Timestamp::now().as_second();
        session.stay.keep(|| self.inner.store.set_search_results(id, &ids, now)).ok_or(Error::SignedOut)??;
        let keys = self.inner.store.keys_by_id(&ids)?;
        let rows = texts.into_iter().filter_map(|text| Some((*keys.get(&text.asset_id.to_string())?, text.rows)));
        Ok(Found { rows: rows.collect(), pictures })
    }

    /// Where a media player streams the video of an asset from: the light version, which starts at once, unless there is
    /// none or the `original` is asked for. Each player needs an address of its own, which gives it the same file for as
    /// long as it plays. Valid while the library is open; call it outside the library's threads.
    pub fn video_url(&self, key: i64, original: bool) -> Result<String> {
        let (asset, album) = match self.inner.store.seen_asset(key)? {
            Some(seen) => (seen.id, Some(seen.album)),
            None => (self.asset_id(key)?, None),
        };
        Ok(self.proxy()?.video_url(Video { asset, album, original }))
    }

    /// Whether what a player got from this `url` is the light version of an original it decodes as well. Blocks; call it
    /// from a worker thread.
    pub fn stands_in_for_original(&self, url: &str) -> Result<bool> {
        let Some(video) = self.inner.proxy.get().and_then(|proxy| proxy.light_video(url)) else {
            return Ok(false);
        };
        let Backend::Elea(client) = self.live_session()?.backend else {
            return Ok(false);
        };
        let (asset, album) = (elea_id(&video.asset)?, video.album.as_deref().map(elea_id).transpose()?);
        let codecs = lock(&self.inner.codecs).clone();
        let request = elea::VideoRequest { range: Some("bytes=0-0"), ..elea::VideoRequest::default() };
        let best = self.inner.runtime.block_on(client.video(asset, album, &codecs, request))?;
        Ok(best.headers().contains_key(elea::HAS_LIGHT_VERSION))
    }

    /// Where a media player streams the motion of a Live Photo from; `None` for other assets.
    /// Valid while the library is open; call it outside the library's threads.
    pub fn live_video_url(&self, key: i64) -> Result<Option<String>> {
        if let Some(seen) = self.inner.store.seen_asset(key)? {
            return if seen.is_live { self.video_url(key, false).map(Some) } else { Ok(None) };
        }
        self.asset_id(key)?;
        let Some(asset) = self.inner.store.live_video_id(key)? else {
            return Ok(None);
        };
        Ok(Some(self.proxy()?.video_url(Video { asset, album: None, original: false })))
    }

    /// Where the map loads its tiles from, up to `{z}/{x}/{y}.png`. The server draws those of an Elea account, dark, with
    /// names in the `language` with this ISO 639-1 code and for a dense screen if `is_double`, and the library keeps
    /// them; Immich serves none, so there the map asks OpenStreetMap. Valid while the library is open; call it outside
    /// the library's threads.
    pub fn map_tiles_url(&self, language: &str, is_double: bool) -> Result<String> {
        match self.session().ok_or(Error::SignedOut)?.backend {
            Backend::Immich(_) => Ok(OPENSTREETMAP_TILES.to_owned()),
            Backend::Elea(_) => Ok(self.proxy()?.tiles_url(map::Style::new(language, is_double))),
        }
    }

    fn proxy(&self) -> Result<&Proxy> {
        let start = || Proxy::start(Arc::downgrade(&self.inner));
        self.inner.runtime.block_on(self.inner.proxy.get_or_try_init(start))
    }

    /// A blurred stand-in drawn until the real image arrives.
    pub fn placeholder(&self, key: i64) -> Result<Option<Image>> {
        self.placeholder_of(key)
    }

    /// Changes when the images of an asset do, so those of another version are stale; 0 when it is not there.
    pub fn version(&self, key: i64) -> Result<u32> {
        Ok(self.inner.store.version(key)?.unwrap_or(0))
    }

    /// The image of an asset in the given size, from the cache or the server. Blocks; call it
    /// from a worker thread.
    pub fn image(&self, key: i64, size: ImageSize) -> Result<Rendition> {
        self.picture_of(key, size)
    }

    /// Like [`Self::image`], but without asking the server. What is not in the cache is stood in for by the best that is;
    /// refused with [`Error::NotKept`] when there is nothing. Blocks; call it from a worker thread.
    pub fn kept_image(&self, key: i64, size: ImageSize) -> Result<Rendition> {
        self.kept_picture_of(key, size)
    }

    /// Caches what was fetched for the account of `session` and hands it on.
    fn keep_media(
        &self,
        session: &Session,
        kind: MediaKind,
        id: &str,
        version: Option<u32>,
        bytes: Vec<u8>,
    ) -> Result<Vec<u8>> {
        session.stay.keep(|| self.inner.media.write(kind, id, version, &bytes)).ok_or(Error::SignedOut)??;
        Ok(bytes)
    }

    fn session(&self) -> Option<Session> {
        self.inner.session()
    }

    /// The session, unless the user is signed out or the server signed the install out.
    fn live_session(&self) -> Result<Session> {
        self.inner.live_session().ok_or(Error::SignedOut)
    }

    /// The server of the account.
    fn backend(&self) -> Result<Backend> {
        Ok(self.live_session()?.backend)
    }
}

impl Inner {
    fn session(&self) -> Option<Session> {
        self.session.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The session while it can reach the server: signed in and not signed out by the server.
    fn live_session(&self) -> Option<Session> {
        self.session().filter(|session| !session.file.expired)
    }

    /// Passes on what the server answered `client`, noting first when it signed that install out.
    fn noting<T>(&self, client: &elea::Client, result: std::result::Result<T, impl Into<Error>>) -> Result<T> {
        let result = result.map_err(Into::into);
        if let Err(Error::Elea(elea::Error::SignedOut)) = &result {
            expire(self, client);
        }
        result
    }
}

/// What the Elea server knows about an asset, in the form the info panel shows.
fn elea_details(asset: elea_protocol::Asset, answered: &Answered) -> Details {
    let suggestions = asset.faces.iter().filter_map(|face| {
        let suggested = face.suggestion.as_ref()?;
        let (id, person) = (face.id.to_string(), suggested.id.to_string());
        let open = face.person.as_ref().is_none_or(|person| person.name.is_none()) && !answered.has_face(&person, &id);
        open.then(|| FaceSuggestion { face: id, person, name: suggested.name.clone().unwrap_or_default() })
    });
    let suggestions = suggestions.collect();
    let drawn = asset.faces.iter().filter(|face| face.drawn).map(|face| face.id.to_string()).collect();
    let original_time = asset.capture_correction.map(|correction| correction.original.map(Moment::from));
    let position =
        |at: elea_protocol::Coordinates| elea_immich::Location { latitude: at.latitude, longitude: at.longitude };
    let original_location = asset.location_correction.map(|correction| correction.original.map(position));
    let german_place = asset.place.as_ref().and_then(|place| place.de.clone());
    let primary = asset.resources.iter().find(|resource| resource.id == asset.primary_resource_id);
    let asset = AssetDetails {
        id: asset.id.to_string(),
        file_name: primary.and_then(|resource| resource.original_filename.clone()).unwrap_or_default(),
        mime_type: primary.and_then(|resource| resource.mime_type.clone()),
        width: asset.width,
        height: asset.height,
        file_size: primary.map(|resource| resource.size),
        description: asset.caption,
        rating: None,
        camera_make: asset.camera.as_ref().and_then(|camera| camera.make.clone()),
        camera_model: asset.camera.as_ref().and_then(|camera| camera.model.clone()),
        lens_model: asset.camera.and_then(|camera| camera.lens),
        f_number: None,
        exposure_time: None,
        iso: None,
        focal_length: None,
        city: asset.place.as_ref().map(|place| place.city.clone()),
        state: asset.place.as_ref().and_then(|place| place.region.clone()),
        country: None,
        country_code: asset.place.map(|place| place.country_code),
        location: asset.location.map(position),
        time_zone: None,
        people: Vec::new(),
    };
    Details { asset, german_place, suggestions, drawn, original_time, original_location }
}

/// Reads the library from the server in the background, unless nobody is signed in or the server signed the install
/// out. Asked while a refresh runs, it runs again afterwards. Returns how many refreshes have ended once one that began
/// after the call has.
fn refresh(inner: &Arc<Inner>) -> Option<u64> {
    let begun = inner.store.begin_refresh();
    let session = inner.live_session()?;
    let mut refreshing = lock(&inner.refreshing);
    let ended = *inner.refreshed.borrow();
    if !refreshing.ask() {
        return Some(ended + 2);
    }
    drop(refreshing);
    let task = Arc::clone(inner);
    inner.runtime.spawn(async move {
        let inner = task;
        inner.events.send(Event::RefreshStarted);
        let stay = &session.stay;
        let result = match &session.backend {
            Backend::Immich(client) => {
                async {
                    let (user, features) = tokio::try_join!(client.current_user(), client.features())?;
                    update_account(&inner, stay, |file| file.update(user, features))?;
                    let snapshot = sync::snapshot(client).await?;
                    stay.keep(|| inner.store.apply(&snapshot, begun)).ok_or(Error::SignedOut)?
                }
                .await
            }
            Backend::Elea(client) => {
                let synced = async {
                    let (me, server) = tokio::try_join!(client.me(), client.server())?;
                    update_account(&inner, stay, |file| file.update_elea(me, &server))?;
                    // Read before the sync and kept after it, so the store already shows what they name in the trash.
                    let epoch = lock(&inner.notices).epoch;
                    let asked = inner.ask_presets();
                    let (notices, sharing, presets) =
                        tokio::try_join!(elea::notices::fetch(client), elea::sharing::fetch(client), client.presets())?;
                    inner.fetch_albums(&session).await?;
                    inner.fetch_pins(client, &session).await?;
                    elea::sync::run(client, &inner.store, stay, begun, elea::sync::PAGE_ROWS).await?;
                    stay.keep(|| inner.keep_presets(asked, &presets)).transpose()?;
                    keep_sharing(&inner, stay, epoch, sharing);
                    keep_notices(&inner, stay, epoch, notices);
                    if elea::sync::begins_anew(client, &inner.store, stay).await? {
                        inner.events.send(Event::Changed);
                        elea::sync::run(client, &inner.store, stay, begun, elea::sync::PAGE_ROWS).await?;
                    }
                    Ok::<_, Error>(())
                }
                .await;
                inner.noting(client, synced)
            }
        };
        let mut refreshing = lock(&inner.refreshing);
        let again = refreshing.end();
        inner.refreshed.send_modify(|ended| *ended += 1);
        drop(refreshing);
        match result {
            Ok(()) => {
                inner.events.send(Event::Changed);
                inner.events.send(Event::RefreshFinished);
                inner.albums_may_be_outdated();
                // The server answers again; changes that waited for it need not wait any longer.
                inner.wake.notify_one();
            }
            // That it got nowhere is nothing to tell whoever signed out.
            Err(_) if stay.has_ended() => inner.events.send(Event::RefreshFinished),
            Err(error) => inner.events.send(Event::RefreshFailed(error.kind(), error.to_string())),
        }
        if again {
            refresh(&inner);
        }
    });
    Some(ended + 1)
}

/// Follows the change events of an Elea server for as long as the session lasts, refreshing on each; replaces the
/// follower of an earlier session. When the server signed the install out, the account expires.
fn follow(inner: &Arc<Inner>) {
    stop_following(inner);
    let Some(Session { backend: Backend::Elea(client), .. }) = inner.live_session() else { return };
    let library = Arc::downgrade(inner);
    let task = inner.runtime.spawn(async move {
        let changed = || {
            if let Some(inner) = library.upgrade() {
                refresh(&inner);
            }
        };
        elea::events::follow(&client, changed).await;
        if let Some(inner) = library.upgrade() {
            expire(&inner, &client);
        }
    });
    *lock(&inner.follower) = Some(task);
}

fn stop_following(inner: &Inner) {
    if let Some(task) = lock(&inner.follower).take() {
        task.abort();
    }
}

/// Notes that the server signed the install out, as it told `client`: the account shows as signed out and nothing is
/// synced or sent until the user signs in again, while the local copy and the queued changes stay.
fn expire(inner: &Inner, client: &elea::Client) {
    let mut session = inner.session.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    // An answer to the token of before must not sign out who has signed in again since.
    let is_told = |current: &&mut Session| {
        !current.file.expired && matches!(&current.backend, Backend::Elea(current) if current.shares_token(client))
    };
    let Some(current) = session.as_mut().filter(is_told) else { return };
    current.file.expired = true;
    // Saved, so a restart does not try the dead token; should that fail, the next request finds out again.
    let _ = current.file.save(&account_path(&inner.paths));
    // Before anyone else can sign in and follow with a token that works.
    stop_following(inner);
    drop(session);
    inner.events.send(Event::AccountChanged);
}

/// Sends queued changes in order, one at a time, for as long as the library is open. A change the
/// server cannot take now is tried again later and holds up the ones after it; a change it rejects
/// is undone.
fn start_sending(inner: &Arc<Inner>) {
    let library = Arc::downgrade(inner);
    let wake = Arc::clone(&inner.wake);
    inner.runtime.spawn(async move {
        let mut sending = Sending::default();
        loop {
            // Holds the library only while it works, so closing it ends this task.
            let next = match library.upgrade() {
                Some(inner) => send_next(&inner, &mut sending).await,
                None => return,
            };
            match next {
                Next::Now => {}
                Next::Later(delay) => {
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = wake.notified() => {}
                    }
                }
                Next::Idle => wake.notified().await,
            }
        }
    });
}

#[derive(Debug, Default)]
struct Sending {
    /// Attempts in a row that did not get through.
    failures: u32,
    /// Whether a change got through since the queue was last empty.
    sent: bool,
    /// The photos taken out of the change that is sent now.
    leaving: Vec<Uuid>,
    /// Those that changes went to the others without.
    left_out: HashSet<Uuid>,
    /// Whose photos these are.
    stay: Stay,
}

enum Next {
    Now,
    Later(Duration),
    /// Until something is queued or the account changes.
    Idle,
}

impl Sending {
    fn wait(&mut self, inner: &Inner, error: &Error) -> Next {
        self.tell_left_out(inner);
        self.failures = self.failures.saturating_add(1);
        hold_up(inner, Some((error.kind(), error.to_string())));
        Next::Later(MAX_RETRY_DELAY.min(Duration::from_secs(1 << self.failures.min(9))))
    }

    /// Once for all the parts of a large change.
    fn tell_left_out(&mut self, inner: &Inner) {
        let photos = std::mem::take(&mut self.left_out);
        if !photos.is_empty() {
            inner.events.send(Event::LeftOut(photos.len()));
        }
    }
}

async fn send_next(inner: &Arc<Inner>, sending: &mut Sending) -> Next {
    if sending.stay.has_ended() {
        *sending = Sending { sent: sending.sent, ..Sending::default() };
    }
    let (session, (id, change)) = match (inner.live_session(), inner.store.next_change()) {
        (_, Err(error)) => return sending.wait(inner, &error),
        (Some(session), Ok(Some(next))) => (session, next),
        _ => {
            // A refresh confirms what arrived and drops the sent changes from the queue.
            if std::mem::take(&mut sending.sent) {
                refresh(inner);
            }
            sending.tell_left_out(inner);
            // Signed out while a change was held up, it no longer is.
            sending.failures = 0;
            hold_up(inner, None);
            return Next::Idle;
        }
    };
    sending.stay = session.stay.clone();
    let sent = match &session.backend {
        Backend::Immich(client) => change.send(client).await,
        Backend::Elea(client) => match session.stay.keep(|| inner.store.command_id(id)) {
            None => return Next::Now,
            Some(Ok(command_id)) => match change.request(command_id, session.file.editing) {
                Some(Request::Command(command)) => inner.noting(client, client.command(&command).await.map(drop)),
                Some(Request::Edit(command)) => inner.noting(client, client.command(&command).await.map(drop)),
                Some(Request::Move(assets)) => inner.noting(client, client.move_assets(&assets).await),
                None => Err(Error::UnknownAsset),
            },
            Some(Err(error)) => return sending.wait(inner, &error),
        },
    };
    let sent = match sent {
        Err(Error::Elea(error)) if change.removes() && change.is_empty_without(error.gone()) => Ok(()),
        sent => sent,
    };
    let in_the_way = match &sent {
        // Someone edited a photo while the server fitted a style to it; it fits it once more.
        Err(Error::Elea(error)) if error.code() == Some(elea::code::PHOTOS_CHANGED) => {
            return Next::Later(Duration::from_secs(1));
        }
        Err(Error::Elea(error)) if change.removes() => error.gone(),
        Err(Error::Elea(error)) => error.in_the_way(),
        _ => &[],
    };
    let settled = session.stay.keep(|| match &sent {
        Ok(()) => inner.store.complete(id).map(|()| false),
        Err(error) if waits(error) => Ok(false),
        // Each time there are fewer photos, so this ends.
        Err(_) if inner.store.leave_out(id, in_the_way)? => Ok(true),
        Err(_) => inner.store.reject(id).map(|()| false),
    });
    match (settled, &sent) {
        // Signed out meanwhile, and the queue is gone.
        (None, _) => return Next::Now,
        (Some(Err(error)), _) => return sending.wait(inner, &error),
        (Some(Ok(true)), _) => {
            if !change.removes() {
                sending.leaving.extend(in_the_way);
            }
            inner.events.send(Event::Changed);
            return Next::Now;
        }
        (Some(Ok(false)), Ok(())) => sending.left_out.extend(sending.leaving.drain(..)),
        // Nothing wrong with the change itself: it waits for the server or for a usable key.
        (Some(Ok(false)), Err(error)) if waits(error) => return sending.wait(inner, error),
        // Perhaps the others are in the next part of it.
        (Some(Ok(false)), Err(_)) if change.is_empty_without(in_the_way) => {
            sending.left_out.extend(sending.leaving.drain(..).chain(in_the_way.iter().copied()));
            inner.events.send(Event::Changed);
        }
        (Some(Ok(false)), Err(error)) => {
            sending.leaving.clear();
            inner.events.send(Event::Changed);
            inner.events.send(Event::ChangeFailed(change.failure(error), error.to_string()));
        }
    }
    sending.failures = 0;
    sending.sent = true;
    hold_up(inner, None);
    inner.events.send(Event::QueueChanged);
    Next::Now
}

/// Whether a change the server did not take can get through later as it is: the server is away or struggling, or the
/// account cannot change anything until the user signs in again. Anything else the server refused for good.
fn waits(error: &Error) -> bool {
    match error {
        Error::Server(elea_immich::Error::Unauthorized | elea_immich::Error::ReadOnly) => true,
        Error::Server(error) => error.is_transient(),
        Error::Elea(error) => matches!(error, elea::Error::SignedOut) || error.is_transient(),
        _ => false,
    }
}

fn hold_up(inner: &Inner, reason: Option<(ErrorKind, String)>) {
    let mut held_up = lock(&inner.held_up);
    if *held_up != reason {
        *held_up = reason;
        drop(held_up);
        inner.events.send(Event::QueueChanged);
    }
}

/// The session of a device the server just signed in, with its token. A device whose user cannot be read is signed out
/// again, so none is left that nobody holds a token for.
async fn elea_session(base: &reqwest::Url, device: elea_protocol::DeviceCreated) -> Result<(Session, String)> {
    let client = elea::Client::new(base.clone(), &device.token)?;
    match client.me().await {
        Ok(me) => {
            let file = AccountFile::elea(base.to_string(), me, device.device_id);
            Ok((Session { backend: Backend::Elea(client), file, stay: Stay::default() }, device.token))
        }
        Err(error) => {
            let _ = client.revoke_device(device.device_id).await;
            Err(error.into())
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keeps the account in step with what the server says about the user: name, login and picture. `update` changes the
/// account file and says whether anything changed.
fn update_account(inner: &Inner, stay: &Stay, update: impl FnOnce(&mut AccountFile) -> bool) -> Result<()> {
    let updated = stay.keep(|| {
        let mut session = inner.session.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Taken already by who is about to end the stay.
        let Some(current) = session.as_mut() else { return Ok(false) };
        let mut file = current.file.clone();
        if !update(&mut file) {
            return Ok(false);
        }
        if file.picture != current.file.picture {
            inner.media.remove(MediaKind::Picture, &file.user_id, None)?;
        }
        file.save(&account_path(&inner.paths))?;
        current.file = file;
        Ok::<_, Error>(true)
    });
    if updated.ok_or(Error::SignedOut)?? {
        inner.events.send(Event::AccountChanged);
    }
    Ok(())
}

/// Holds the notices fetched for an account since `epoch`, unless the user changed them since or signed out.
fn keep_notices(inner: &Inner, stay: &Stay, epoch: u64, notices: elea::notices::Notices) {
    let changed = stay.keep(|| {
        let mut held = lock(&inner.notices);
        if held.epoch != epoch || held.current.as_ref() == Some(&notices) {
            return false;
        }
        held.current = Some(notices);
        true
    });
    if changed == Some(true) {
        inner.events.send(Event::NoticesChanged);
    }
}

/// Like [`keep_notices`], for the invitations and the rules.
fn keep_sharing(inner: &Inner, stay: &Stay, epoch: u64, sharing: elea::sharing::Sharing) {
    let changed = stay.keep(|| {
        let mut held = lock(&inner.notices);
        if held.epoch != epoch || held.sharing.as_ref() == Some(&sharing) {
            return false;
        }
        held.sharing = Some(sharing);
        true
    });
    if changed == Some(true) {
        inner.events.send(Event::SharingChanged);
    }
}

/// Starts a new epoch of the notices and returns it.
fn advance_notices(inner: &Inner) -> u64 {
    let mut held = lock(&inner.notices);
    held.epoch += 1;
    held.epoch
}

fn forget_notices(inner: &Inner) {
    let mut held = lock(&inner.notices);
    held.epoch += 1;
    let (notices, sharing) = (held.current.take().is_some(), held.sharing.take().is_some());
    drop(held);
    if notices {
        inner.events.send(Event::NoticesChanged);
    }
    if sharing {
        inner.events.send(Event::SharingChanged);
    }
}

fn account_path(paths: &Paths) -> PathBuf {
    paths.data.join("account.json")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Refreshing;
    use crate::elea::testing::{MemorySecrets, open, paths};

    #[test]
    fn a_refresh_asked_for_while_one_runs_follows_it_once() {
        let mut refreshing = Refreshing::default();
        assert!(refreshing.ask());
        assert!(!refreshing.ask());
        assert!(!refreshing.ask());
        assert!(refreshing.end());

        assert!(refreshing.ask());
        assert!(!refreshing.end());
        assert!(refreshing.ask(), "one asked for after the end has to start");
    }

    #[test]
    fn a_task_that_holds_the_library_last_closes_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let (library, _events) = open(&paths(&directory), &MemorySecrets::default());
        let (go, gone) = tokio::sync::oneshot::channel::<()>();
        let (closed, done) = std::sync::mpsc::channel();
        let held = std::sync::Arc::clone(&library.inner);
        library.inner.runtime.spawn(async move {
            let _ = gone.await;
            drop(held);
            let _ = closed.send(());
        });

        drop(library);
        go.send(()).expect("the task waits");

        done.recv_timeout(Duration::from_secs(5)).expect("the task closed the library without panicking");
    }
}
