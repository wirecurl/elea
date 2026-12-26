use std::fmt;

use elea_editing::Image;
use elea_protocol::{
    Collection as PhotoCollection, FacePlace, FoundRow, LinkAccess, PERSPECTIVE_SINCE, PictureSearch, PlaceNames,
    TimelineScope,
};
use serde::Deserialize;
use serde::de::value::StrDeserializer;

use crate::error::ErrorKind;

/// One asset as the timeline needs it, small enough to hold the whole library in memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssetRow {
    /// Stable local key of the asset; survives refreshes.
    pub key: i64,
    /// Local wall-clock time where the photo was taken, as seconds since 1970 read as UTC.
    pub local_time: i64,
    /// Where the timeline places it: at `local_time`, or when it was added or edited in a collection of what recently was.
    pub placed_time: i64,
    pub ratio: f32,
    /// Average colour from the thumbhash, `0xRRGGBB`.
    pub color: u32,
    /// Combination of the `flags` constants.
    pub flags: u32,
    pub duration_ms: u32,
    /// Changes when the asset shows another picture, for another file to show or a new edit.
    pub version: u32,
    /// How many photos the asset stands for as the one shown of its stack; 0 when only for itself.
    pub stack: u32,
}

/// One photo of a stack, as a scope shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StackMember {
    pub asset: AssetRow,
    /// The photo the stack is shown as wherever that one is shown.
    pub is_key: bool,
}

pub mod flags {
    pub const FAVORITE: u32 = 1;
    pub const VIDEO: u32 = 1 << 1;
    pub const LIVE_PHOTO: u32 = 1 << 2;
    pub const ARCHIVED: u32 = 1 << 3;
    pub const TRASHED: u32 = 1 << 4;
    /// In the household's shared library.
    pub const SHARED: u32 = 1 << 5;
    /// Shown another way than its file.
    pub const EDITED: u32 = 1 << 6;
    /// The user sees it through the album alone: it is in none of their libraries.
    pub const ALBUM_ONLY: u32 = 1 << 7;
    /// The user may take it out of the album it is shown in.
    pub const REMOVABLE: u32 = 1 << 8;
    /// Its file may leave the album it is shown in; always so for what is in a library of the user.
    pub const SAVABLE: u32 = 1 << 9;
}

/// A part of the library shown as one timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Everything in the timeline: not archived, hidden or trashed.
    Library,
    Favorites,
    /// What fits by what is known of it. Recently Added and Recently Edited are in the order of that.
    Collection(PhotoCollection),
    Archive,
    Trash,
    Album(String),
    Person(String),
    /// Assets taken in a city, as reverse geocoding named it.
    Place(String),
    /// The assets of a memory, in the order of the timeline or the one Immich chose.
    Memory(String),
    /// What the server's search found, best match first; by the [`PhotoSearch::id`].
    Search(String),
    /// The assets one of the user's notices names that are still in the trash.
    Notice(String),
}

/// What a user can have at the top of their collections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    Favorites,
    /// The page of all places.
    Places,
    Collection(PhotoCollection),
    Album(String),
    Person(String),
    /// By its city, as in [`Scope::Place`].
    Place(String),
}

/// The key a collection has on the server.
#[must_use]
pub fn collection_key(collection: PhotoCollection) -> String {
    match serde_json::to_value(collection) {
        Ok(serde_json::Value::String(key)) => key,
        // A name without fields is always written as a string.
        _ => String::new(),
    }
}

/// The collection with a [`collection_key`]; `None` for one this version does not know.
#[must_use]
pub fn collection_with(key: &str) -> Option<PhotoCollection> {
    PhotoCollection::deserialize(StrDeserializer::<serde::de::value::Error>::new(key)).ok()
}

/// What photos are searched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoSearch {
    pub text: String,
    /// Only what belongs to it.
    pub collection: Option<PhotoCollection>,
}

impl PhotoSearch {
    /// Tells its results apart from those of others.
    #[must_use]
    pub fn id(&self) -> String {
        match self.collection {
            // Nobody types a line break into a search.
            Some(collection) => format!("{}\n{}", collection_key(collection), self.text),
            None => self.text.clone(),
        }
    }

    /// The search with this [`PhotoSearch::id`].
    #[must_use]
    pub fn with_id(id: &str) -> Self {
        let within = id.split_once('\n').and_then(|(key, text)| Some((collection_with(key)?, text)));
        match within {
            Some((collection, text)) => Self { text: text.to_owned(), collection: Some(collection) },
            None => Self { text: id.to_owned(), collection: None },
        }
    }
}

/// Which of the user's libraries timelines show, on a server with a shared library.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LibraryFilter {
    /// Both; a personal asset whose file the same view shows from the shared library as well is shown once, from there.
    #[default]
    All,
    Personal,
    Shared,
}

/// Joins to the resources `p` the assets `s` of the shared library with the same file.
const COPIES: &str = "JOIN resources r ON r.sha256 = p.sha256
    JOIN assets s ON s.id = r.asset_id
    JOIN libraries l ON l.id = s.library_id AND l.kind = 'shared'";

impl From<LibraryFilter> for TimelineScope {
    fn from(filter: LibraryFilter) -> Self {
        match filter {
            LibraryFilter::All => Self::All,
            LibraryFilter::Personal => Self::Personal,
            LibraryFilter::Shared => Self::Shared,
        }
    }
}

impl LibraryFilter {
    /// The SQL condition on asset `a`, without regard to copies.
    pub(crate) fn clause(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Personal => "AND a.library_id IN (SELECT id FROM libraries WHERE kind = 'personal')",
            Self::Shared => "AND a.library_id IN (SELECT id FROM libraries WHERE kind = 'shared')",
        }
    }

    /// As [`LibraryFilter::clause`], and leaves out the personal copies of what a view shows from the shared library.
    /// `shown` is the condition by which the view shows asset `s`, whose personal copy has its file as resource `p`.
    pub(crate) fn clause_once(self, shown: &str) -> String {
        // Begins with the few files that are there twice, instead of with everything in the shared library.
        self.without_copies(&format!(
            "a.primary_resource_id NOT IN (
                SELECT p.id FROM (SELECT sha256 FROM resources GROUP BY sha256 HAVING COUNT(*) > 1) d
                CROSS JOIN resources p ON p.sha256 = d.sha256 {COPIES} WHERE {shown})"
        ))
    }

    /// As [`LibraryFilter::clause_once`] for a query of few assets: looks each up instead of listing all copies first.
    pub(crate) fn clause_once_for_few(self, shown: &str) -> String {
        self.without_copies(&format!(
            "NOT EXISTS (SELECT 1 FROM resources p {COPIES} WHERE {shown} AND p.id = a.primary_resource_id)"
        ))
    }

    fn without_copies(self, is_no_copy: &str) -> String {
        match self {
            // Immich assets belong to no library and always show.
            Self::All => format!(
                "AND (a.library_id IS NULL OR a.library_id NOT IN (SELECT id FROM libraries WHERE kind = 'personal')
                    OR {is_no_copy})"
            ),
            Self::Personal | Self::Shared => self.clause().to_owned(),
        }
    }
}

/// Where an asset of an Elea server comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetOrigin {
    /// In the shared library, else in the user's personal library.
    pub shared: bool,
    /// The shared library's name.
    pub library_name: Option<String>,
    /// Who added it; `None` when the server did not name them.
    pub contributor: Option<String>,
}

/// Which libraries some assets are in, as the store shows them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Whereabouts {
    /// Some are in the user's personal library.
    pub personal: bool,
    /// Some are in the shared library.
    pub shared: bool,
    /// Someone else added some of those in the shared library, so only they move them back.
    pub others: bool,
}

/// What a move to the other library did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The assets that were not there already.
    pub keys: Vec<i64>,
    /// Whether the user can move all of them back.
    pub reversible: bool,
}

/// The order an album is shown in on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumOrder {
    /// By when they were taken, the earliest first.
    Oldest,
    /// The latest first.
    Newest,
    /// What was added to the album last comes first.
    Added,
}

/// What the user is in an album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumRole {
    /// Made it: names, shares and deletes it, and takes any photo out.
    Owner,
    /// Adds photos and takes out those they added.
    Contributor,
    Viewer,
}

/// An album of the user's or one shared with them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of the album")]
pub struct AlbumSummary {
    pub id: String,
    pub name: String,
    /// As the server counts, including assets this library does not show.
    pub count: u32,
    /// Key of the cover asset, when it can be shown.
    pub cover: Option<i64>,
    /// Somebody chose the cover, not the server.
    pub is_cover_chosen: bool,
    /// Seconds since 1970 of the oldest and the newest asset.
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// Others see it as well, or it is somebody else's.
    pub shared: bool,
    pub role: AlbumRole,
    /// The name of whose it is; `None` if that is the user.
    pub owner: Option<String>,
    /// With how many people the owner shares it; 0 on Immich, which only says whether it is shared.
    pub members: u32,
    /// It fills itself by criteria, so nobody adds anything to it or takes it out.
    pub is_smart: bool,
    /// Something in the criteria of the user's own smart album is gone.
    pub lacks_criteria: bool,
    /// What is in it is known here; else that is still to be read from the server.
    pub is_read: bool,
}

/// Whom an album is shared with, as everybody in it sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSharing {
    pub owner: Member,
    /// By name.
    pub members: Vec<AlbumMember>,
    /// Members may save the originals of what is in none of their libraries.
    pub allows_downloads: bool,
    /// Whether the user can share the album with more people: it is theirs and its criteria leave nothing out.
    pub is_shareable: bool,
}

/// Somebody an album is shared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumMember {
    pub id: String,
    pub name: String,
    /// The signed-in user.
    pub is_user: bool,
    /// May add to the album, not only look at it.
    pub can_add: bool,
    /// The assets they added, which leave the album with them.
    pub count: u32,
}

/// The links that show an album of the user's to people without an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumLinks {
    /// The newest first.
    pub links: Vec<AlbumLink>,
    /// Whether the user can make more: the criteria of the album leave nothing out.
    pub is_shareable: bool,
}

/// A link to an album. The server tells its address only when it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumLink {
    pub id: String,
    /// Only the owner sees it.
    pub label: Option<String>,
    /// In seconds since 1970, as `expires_at`.
    pub created_at: i64,
    /// From then on the link no longer works.
    pub expires_at: Option<i64>,
    pub has_password: bool,
    pub allows_downloads: bool,
    pub access: LinkAccess,
}

/// A link to make.
#[derive(Clone, Default)]
pub struct NewAlbumLink {
    pub label: Option<String>,
    /// In seconds since 1970.
    pub expires_at: Option<i64>,
    pub password: Option<String>,
    pub allows_downloads: bool,
    /// Needed for a smart album.
    pub accepts_future_photos: bool,
}

impl fmt::Debug for NewAlbumLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewAlbumLink")
            .field("label", &self.label)
            .field("expires_at", &self.expires_at)
            .field("allows_downloads", &self.allows_downloads)
            .field("accepts_future_photos", &self.accepts_future_photos)
            .finish_non_exhaustive()
    }
}

/// What adding to an album or taking out of it did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumChanged {
    /// The assets that came into the album or went; those that were as wanted before do not count.
    pub count: usize,
    /// Takes it back when it is handed to [`crate::Library::undo_in_album`]. To be kept as it is; empty when there is
    /// nothing to undo.
    pub undo: String,
}

/// What an album says about an asset in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumEntry {
    /// The user sees it through the album alone.
    pub is_album_only: bool,
    /// The name of who added it; `None` if that was the user, or nobody has told.
    pub added_by: Option<String>,
    /// The wall clock where it was taken, in seconds as if it were UTC; `None` when nobody knows.
    pub taken_at: Option<i64>,
    /// In pixels, width first.
    pub size: Option<(u32, u32)>,
}

/// What can be said of the collections of a library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collections {
    /// Those that hold something; `None` while there are photos of which nobody has said yet where they belong.
    pub all: Option<Vec<CollectionSummary>>,
    /// Whether the server can say where photos belong; `None` as long as there was no need to ask it.
    pub is_told: Option<bool>,
    /// Whether the server recognises what photos show, as far as it has told.
    pub tells_contents: bool,
    /// Whether everything the server has is here, which it is not either while all of it comes anew.
    pub is_complete: bool,
}

/// A collection that holds something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectionSummary {
    pub collection: PhotoCollection,
    /// A stack counts once.
    pub count: u32,
    /// Key of the first asset its timeline shows.
    pub cover: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonSummary {
    pub id: String,
    /// Empty until someone names the person.
    pub name: String,
    pub favorite: bool,
    /// Left out where people are listed, unless the user asks for them.
    pub hidden: bool,
    /// Of the shared library, seen and changed by its members.
    pub shared: bool,
    /// The photos of the timeline that show the person, a stack once; 0 on Immich, which does not say.
    pub count: u32,
    /// What [`crate::Library::face`] shows the person by; `None` while all their photos are in the trash.
    pub cover: Option<String>,
}

/// A face in a photo.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub id: String,
    /// Whose it is, once the server or a user knows.
    pub person: Option<FacePerson>,
    /// In parts of the photo as shown; without width or height once an edit cut the face away.
    pub place: FacePlace,
    /// Whether the store knows that a user drew the frame; [`Details::drawn`] knows of the others.
    pub drawn: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoFaces {
    /// Names the turn and crop of the picture the places are in; `None` for the photo as its file is.
    pub geometry: Option<String>,
    /// Whether frames can be drawn and moved: only in a picture of the server, which knows where they are then.
    pub takes_frames: bool,
    pub faces: Vec<Face>,
}

/// Who a face shows: somebody there is, by their id, or somebody new, by their name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Person(String),
    New(String),
}

/// Which faces a decision is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaceChoice {
    Faces(Vec<String>),
    /// Those of a person in the photos with these keys and in the rest of their stacks.
    Photos {
        person: String,
        keys: Vec<i64>,
    },
}

/// How an Elea server finds people.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeopleStatus {
    /// Whether it looks for faces. People found before it stopped stay.
    pub enabled: bool,
    /// Whether the user may change that.
    pub admin: bool,
    /// How many suggestions wait for an answer.
    pub suggestions: u32,
}

/// What an Elea server is not sure about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeopleSuggestions {
    /// Those with the most faces first.
    pub faces: Vec<SuggestedFaces>,
    /// The most alike first.
    pub alike: Vec<AlikePeople>,
}

/// Faces that may be a person's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedFaces {
    pub person: PersonSummary,
    /// The best looking; the next come once these are answered.
    pub faces: Vec<String>,
    /// How many there are in all.
    pub count: u32,
}

/// Two people who may be one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlikePeople {
    pub one: PersonSummary,
    pub other: PersonSummary,
}

/// What the server knows about an asset beyond the timeline.
#[derive(Debug, Clone)]
pub struct Details {
    pub asset: elea_immich::AssetDetails,
    /// What city and region of an Elea asset are called in German, unless that is the same.
    pub german_place: Option<PlaceNames>,
    /// Of an Elea asset.
    pub suggestions: Vec<FaceSuggestion>,
    /// Of an Elea asset, the faces whose frame a user drew.
    pub drawn: Vec<String>,
    /// What the file says when the capture time was corrected; `None` inside when it has none.
    pub original_time: Option<Option<Moment>>,
    /// What the file says when the location was corrected; `None` inside when it has none.
    pub original_location: Option<Option<elea_immich::Location>>,
}

/// A wall-clock time where an asset was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// Seconds since 1970 as if the clock showed UTC.
    pub local: i64,
    /// Of a second.
    pub nanos: u32,
    /// Seconds east of UTC, when known.
    pub offset: Option<i32>,
}

/// What the capture times of some assets have in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTimes {
    /// Those with a capture time, the earliest first.
    pub dated: Vec<i64>,
    pub first: Option<Moment>,
    pub last: Option<Moment>,
    /// The one all of them have; `None` when they differ, when it is unknown or when only the server could tell.
    pub offset: Option<i32>,
    /// What the file of one alone says when that was corrected; `None` inside when the file has no capture time.
    pub original: Option<Option<Moment>>,
}

/// A correction of when or where assets were taken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Correction {
    Time(Moment),
    /// By seconds, back when negative. Every asset needs a capture time.
    Shift(i64),
    /// Seconds east of UTC, for the same time on the clock. Every asset needs a capture time.
    Offset(i32),
    /// The one the file has.
    OriginalTime,
    Location(elea_immich::Location),
    NoLocation,
    /// The one the file has.
    OriginalLocation,
}

/// What a correction did.
#[derive(Debug)]
pub struct Corrected {
    /// What [`crate::Library::undo_corrections`] takes back.
    pub commands: Vec<String>,
    /// How many assets it corrected.
    pub count: usize,
    /// How many it did not, as they are gone or in the trash.
    pub left_out: usize,
    /// Why it stopped before all were.
    pub failed: Option<crate::Error>,
}

/// A city, town or village the server knows.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundPlace {
    pub city: String,
    pub region: Option<String>,
    /// Missing when both have no other name in German.
    pub german: Option<PlaceNames>,
    /// As its ISO 3166 code.
    pub country_code: String,
    pub location: elea_immich::Location,
}

/// A place the criteria of an album can name, by its `GeoNames` id.
#[derive(Debug, Clone, PartialEq)]
pub struct RulePlace {
    pub id: u32,
    pub place: FoundPlace,
}

/// Who a face may be, for the user to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceSuggestion {
    pub face: String,
    pub person: String,
    pub name: String,
}

/// A person a face shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacePerson {
    pub id: String,
    /// Empty until someone names the person.
    pub name: String,
}

/// A city, and what it is called in German when the server says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CityNames {
    pub city: String,
    pub german: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaceSummary {
    /// What tells the place apart, too.
    pub city: String,
    /// Only an Elea server names it, as well as what both are called in German where that differs.
    pub region: Option<String>,
    pub german: Option<PlaceNames>,
    pub country: Option<String>,
    /// The country as its ISO 3166 code, as an Elea server sends it instead of the name.
    pub country_code: Option<String>,
    pub count: u32,
    /// Key of the newest asset taken there.
    pub cover: i64,
    /// Where the cover was taken.
    pub location: Option<elea_immich::Location>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    OnThisDay,
    Birthday,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemorySummary {
    pub id: String,
    pub kind: MemoryKind,
    /// The year the photos are from.
    pub year: i32,
    /// When Immich shows the memory, as seconds since 1970; for "on this day" memories the same day of the year as the
    /// photos. Of a memory computed here, the local time of its newest photo.
    pub shown_at: i64,
    /// The same of its oldest photo, which 28 and 29 February as one memory may have from another day.
    pub shown_from: i64,
    /// Whose birthday a birthday memory is about.
    pub person_name: Option<String>,
    /// Assets of the memory that are in the library.
    pub count: u32,
    pub cover: Option<i64>,
}

/// Other members put assets the user contributed to the shared library in the trash. While the user has not seen a
/// notice, further assets put in the trash join it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    /// The names of who put the assets in the trash, the latest first.
    pub trashed_by: Vec<String>,
    /// When an asset last joined it, as seconds since 1970.
    pub updated_at: i64,
    pub seen: bool,
    /// How many assets it names.
    pub count: u32,
    /// How many of them were deleted for good since.
    pub deleted: u32,
    /// Keys of those the library shows in the trash.
    pub trashed: Vec<i64>,
    /// Keys of the latest few of them, to show.
    pub previews: Vec<i64>,
}

/// Something that needs the user's attention. It goes by itself once it is solved; when it gets worse, a new one that is
/// not seen yet takes its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub id: String,
    /// Seconds since 1970.
    pub created_at: i64,
    pub seen: bool,
    pub about: AlertSubject,
}

/// All but `SilentDevice` are for the admins of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertSubject {
    /// A disk of the server fills up: the one with the originals, or one with nothing but what is made from them.
    Space { shortage: Shortage, originals: bool },
    /// The nightly snapshot of the server's database failed.
    SnapshotFailed,
    /// The server made no snapshot of its database for two days.
    SnapshotOverdue,
    /// Originals are missing or damaged.
    Damage { originals: u32 },
    /// A device of the user that backed up regularly has not been heard from for a while.
    SilentDevice {
        device_id: String,
        name: String,
        /// Seconds since 1970.
        last_seen_at: i64,
    },
}

/// What waits for space on a disk of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortage {
    /// Nothing yet.
    Low,
    /// Thumbnails, videos in other formats, search and faces of new photos.
    DerivedWaits,
    /// Uploads as well.
    Full,
}

/// Somebody shares an album with the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedAlbum {
    pub id: String,
    pub album: String,
    /// The album's name.
    pub name: String,
    pub owner: String,
    pub role: AlbumRole,
    /// Seconds since 1970.
    pub created_at: i64,
    pub seen: bool,
}

/// The notices of an Elea account, as the server last sent them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notices {
    /// The newest first.
    pub alerts: Vec<Alert>,
    /// The newest first.
    pub albums: Vec<SharedAlbum>,
    /// The newest first.
    pub entries: Vec<Notice>,
    /// How many of them all are not seen.
    pub unseen: u32,
    /// Whether the user is told when others put their assets in the trash; `None` until the server said.
    pub trashed: Option<bool>,
}

/// The shared library of the household and the user's part in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Household {
    /// `None` while the user is not a member.
    pub library: Option<SharedLibrary>,
    /// Invitations to the user; empty until the server said.
    pub received: Vec<Invitation>,
    /// Invitations of others that wait for their answer, for members to see.
    pub sent: Vec<Invitation>,
    /// `None` until the server said.
    pub rules: Option<Vec<SharingRule>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedLibrary {
    pub name: String,
    /// In the order they joined.
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    /// The signed-in user.
    pub is_user: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub id: String,
    /// The name of who is invited.
    pub user: String,
    pub invited_by: String,
    /// Seconds since 1970.
    pub created_at: i64,
}

/// Someone with an account on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

/// New photos and videos of the user that match a rule go into the shared library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharingRule {
    /// Only what was taken on or after this day, as a Julian day number.
    pub start_day: Option<i32>,
    pub camera_only: bool,
}

/// What a search tells beside which assets it found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// By which text the assets with these keys were found, where it was one.
    pub rows: Vec<(i64, Vec<FoundRow>)>,
    /// Whether what the photos show was searched, too.
    pub pictures: PictureSearch,
}

/// Changes on their way to the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    /// Changes the server does not have yet.
    pub pending: u32,
    /// Why the oldest of them could not be sent yet, and the details; `None` while nothing holds
    /// them up.
    pub held_up: Option<(ErrorKind, String)>,
}

/// An asset's image with the version of the rendition it was made from; see [`AssetRow::version`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendition {
    pub image: Image,
    pub version: u32,
    /// Whether this is not the image asked for but the best there is until that can be had: a smaller one, or the photo
    /// as it was before its last edit.
    pub stands_in: bool,
}

/// Sizes the UI asks for. Small and regular come from the server's thumbnail, large and full
/// from its preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageSize {
    /// At most 64 pixels on the long side, for dense grids.
    Small,
    /// The thumbnail as the server renders it, about 250 pixels.
    Regular,
    /// At most 768 pixels on the long side, for large tiles.
    Large,
    /// The preview as the server renders it, about 1440 pixels, for the viewer.
    Full,
}

/// The kind of server an account is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    #[default]
    Immich,
    Elea,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub kind: ServerKind,
    pub server: String,
    pub user_name: String,
    /// The email address on Immich, the username on Elea.
    pub login: String,
    pub read_only: bool,
    /// The colour Immich gives the user's initials, such as "purple"; may be empty.
    pub avatar_color: String,
    /// Changes whenever the profile picture does; `None` without one.
    pub picture: Option<String>,
    /// Whether trashed assets can be restored. Without a trash the server deletes them for good.
    pub keeps_trash: bool,
    /// What an Elea server draws of an edit: from 1 on texture, clarity, dehazing and the vignette, from 2 on
    /// grain.
    pub editing: u32,
    /// The server signed this install out. The local copy and the queued changes stay until the user signs in
    /// again; nothing is synced meanwhile.
    pub expired: bool,
}

impl Account {
    /// Whether the server takes an edit with a perspective and draws it.
    #[must_use]
    pub fn draws_perspective(&self) -> bool {
        self.editing >= PERSPECTIVE_SINCE
    }
}
