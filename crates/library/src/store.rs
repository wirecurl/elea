use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use base64ct::{Base64, Encoding};
use elea_immich::{Album, AssetKind, Location, Memory, Person, TimelineAsset, Visibility};
use elea_protocol::PlaceNames;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use uuid::Uuid;

use crate::changes::{Change, Undo, from_json};
use crate::error::{Error, Result};
use crate::model::{
    AssetOrigin, AssetRow, CityNames, LibraryFilter, Member, MemoryKind, MemorySummary, Moved, PlaceSummary, Scope,
    SharedLibrary, Whereabouts, flags,
};

mod albums;
mod captures;
mod collections;
mod contents;
mod edits;
mod entries;
mod memories;
mod mirror;
mod people;
mod pins;
mod stacks;

pub(crate) use contents::{Said, show_content};
pub use edits::{EditStatus, EditSummary};
pub(crate) use edits::{MadeEdit, PhotoSource, show_edit};
pub(crate) use entries::{Kept, NOT_SYNCED, SeenAsset};
pub(crate) use people::FacePicture;

use stacks::STACK_COLUMNS;

/// What [`asset_row`] reads of asset `a`.
const COLUMNS: &str = "a.key, a.taken_at + a.utc_offset, a.ratio, a.color, a.is_favorite, a.is_video,
    a.live_video_id IS NOT NULL AND a.edit IS NULL, a.visibility = 'archive', a.is_trashed, a.duration_ms, a.thumbhash,
    IFNULL(a.library_id = (SELECT id FROM libraries WHERE kind = 'shared'), 0), a.edit IS NOT NULL, a.made";
/// What the timeline shows, before the library filter.
fn visible(asset: &str) -> String {
    format!("{asset}.visibility = 'timeline' AND {asset}.is_trashed = 0")
}
const BY_TIME: &str = "ORDER BY a.taken_at + a.utc_offset DESC, a.key DESC";

/// Schema changes in order; the index of each entry plus one is the version it produces.
const MIGRATIONS: &[&str] = &[
    r"
    CREATE TABLE assets (
        key INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        owner_id TEXT NOT NULL,
        taken_at INTEGER NOT NULL,
        utc_offset INTEGER NOT NULL,
        uploaded_at INTEGER NOT NULL,
        ratio REAL NOT NULL,
        thumbhash TEXT,
        color INTEGER NOT NULL,
        is_video INTEGER NOT NULL,
        duration_ms INTEGER,
        is_favorite INTEGER NOT NULL,
        visibility TEXT NOT NULL,
        is_trashed INTEGER NOT NULL,
        live_video_id TEXT,
        city TEXT,
        country TEXT,
        latitude REAL,
        longitude REAL
    ) STRICT;
    CREATE INDEX assets_by_local_time ON assets (taken_at + utc_offset DESC, key DESC);
    CREATE INDEX assets_by_upload ON assets (uploaded_at DESC);
    CREATE INDEX assets_by_city ON assets (city);

    CREATE TABLE albums (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL,
        cover_id TEXT,
        asset_count INTEGER NOT NULL,
        start_at INTEGER,
        end_at INTEGER,
        updated_at INTEGER NOT NULL,
        shared INTEGER NOT NULL,
        members_updated_at INTEGER
    ) STRICT;

    CREATE TABLE people (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        is_hidden INTEGER NOT NULL,
        is_favorite INTEGER NOT NULL,
        birth_date TEXT,
        members_updated_at INTEGER
    ) STRICT;

    CREATE TABLE members (
        collection TEXT NOT NULL,
        asset_id TEXT NOT NULL,
        PRIMARY KEY (collection, asset_id)
    ) STRICT, WITHOUT ROWID;

    CREATE TABLE memories (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        memory_at INTEGER NOT NULL,
        year INTEGER NOT NULL,
        person_name TEXT
    ) STRICT;

    CREATE TABLE memory_assets (
        memory_id TEXT NOT NULL REFERENCES memories (id) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        asset_id TEXT NOT NULL,
        PRIMARY KEY (memory_id, position)
    ) STRICT, WITHOUT ROWID;
",
    r"
    -- The order the server lists people in, most photographed first.
    ALTER TABLE people ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
",
    r"
    -- What the server found for the last few queries, best match first.
    CREATE TABLE search_results (
        query TEXT NOT NULL,
        position INTEGER NOT NULL,
        asset_id TEXT NOT NULL,
        searched_at INTEGER NOT NULL,
        PRIMARY KEY (query, position)
    ) STRICT, WITHOUT ROWID;
",
    r"
    -- Changes the user made, oldest first, as JSON; sent_epoch is set once the server has one.
    CREATE TABLE changes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        change TEXT NOT NULL,
        undo TEXT NOT NULL,
        sent_epoch INTEGER
    ) STRICT;
",
    r"
    -- What an Elea server sends beyond the assets; empty for an Immich account. owner_id holds an Elea asset's
    -- contributor.
    CREATE TABLE users (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL
    ) STRICT;

    CREATE TABLE libraries (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        name TEXT
    ) STRICT;

    CREATE TABLE library_members (
        library_id TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        user_id TEXT NOT NULL,
        PRIMARY KEY (library_id, position)
    ) STRICT, WITHOUT ROWID;

    CREATE TABLE stacks (
        id TEXT PRIMARY KEY,
        library_id TEXT NOT NULL,
        kind TEXT NOT NULL,
        key_asset_id TEXT NOT NULL
    ) STRICT;

    CREATE TABLE resources (
        id TEXT PRIMARY KEY,
        asset_id TEXT NOT NULL,
        sha256 TEXT NOT NULL,
        original_filename TEXT
    ) STRICT;
    CREATE INDEX resources_by_asset ON resources (asset_id);
    CREATE INDEX resources_by_sha256 ON resources (sha256);

    ALTER TABLE assets ADD COLUMN library_id TEXT;
    ALTER TABLE assets ADD COLUMN stack_id TEXT;
    ALTER TABLE assets ADD COLUMN primary_resource_id TEXT;
    CREATE INDEX assets_by_library ON assets (library_id);

    -- When an asset joined an album; Elea albums show the one added last.
    ALTER TABLE members ADD COLUMN added_at INTEGER;
    -- Elea sends no counts, dates or cover with an album, so they come from its members.
    ALTER TABLE albums ADD COLUMN summarized_here INTEGER NOT NULL DEFAULT 0;

    -- The id an Elea command is sent under, made before it is first sent, so a retry is applied once.
    ALTER TABLE changes ADD COLUMN command_id TEXT;

    -- Where the sync with an Elea server stands. While resyncing, what the pages bring is recorded in
    -- resync_seen, and what they did not bring is removed after the last page.
    CREATE TABLE sync_state (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        cursor TEXT,
        resyncing INTEGER NOT NULL
    ) STRICT;
    INSERT INTO sync_state (id, cursor, resyncing) VALUES (1, NULL, 0);

    CREATE TABLE resync_seen (
        kind TEXT NOT NULL,
        id TEXT NOT NULL,
        PRIMARY KEY (kind, id)
    ) STRICT, WITHOUT ROWID;
",
    r"
    -- An Elea server names the country of a place by its ISO 3166 code, which the app names; Immich sends the name.
    ALTER TABLE assets ADD COLUMN country_code TEXT;

    -- Assets synced before came without their place, so the next sync brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The library the server has an asset in, while library_id shows it where a queued change moves it.
    ALTER TABLE assets ADD COLUMN server_library_id TEXT;
    UPDATE assets SET server_library_id = library_id;
    CREATE INDEX assets_by_server_library ON assets (server_library_id);
",
    r"
    -- Photos with a video inside their own file synced before as plain photos.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- Whether taken_at is when the asset was taken; an Elea asset without a capture time has there when it arrived.
    ALTER TABLE assets ADD COLUMN is_dated INTEGER NOT NULL DEFAULT 1;

    -- Assets synced before did not tell, so the next sync brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The fraction of the second of the capture time, which orders the photos of a burst.
    ALTER TABLE assets ADD COLUMN taken_nanos INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX assets_by_stack ON assets (stack_id) WHERE stack_id IS NOT NULL;

    -- The key photo the server has, while key_asset_id is the one a queued change picks.
    ALTER TABLE stacks ADD COLUMN server_key_asset_id TEXT NOT NULL DEFAULT '';
    UPDATE stacks SET server_key_asset_id = key_asset_id;

    -- Assets synced before came without the fraction, so the next sync brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- What the server has, while the columns without the prefix show it with the queued changes on top.
    ALTER TABLE assets ADD COLUMN server_is_favorite INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE assets ADD COLUMN server_visibility TEXT NOT NULL DEFAULT 'timeline';
    ALTER TABLE assets ADD COLUMN server_is_trashed INTEGER NOT NULL DEFAULT 0;
    UPDATE assets
    SET server_is_favorite = is_favorite, server_visibility = visibility, server_is_trashed = is_trashed;

    -- The oldest waiting change of an asset tells what the server had before it.
    UPDATE assets SET server_is_favorite = before.value FROM (
        SELECT i.value AS id, NOT c.change ->> '$.favorite' AS value, MIN(c.id)
        FROM changes c, json_each(c.undo, '$.changed') i
        WHERE c.sent_epoch IS NULL AND c.change ->> '$.kind' = 'favorite' GROUP BY i.value) before
    WHERE assets.id = before.id;
    UPDATE assets SET server_visibility = before.value FROM (
        SELECT i.value AS id, iif(c.change ->> '$.archived', 'timeline', 'archive') AS value, MIN(c.id)
        FROM changes c, json_each(c.undo, '$.changed') i
        WHERE c.sent_epoch IS NULL AND c.change ->> '$.kind' = 'archive' GROUP BY i.value) before
    WHERE assets.id = before.id;
    UPDATE assets SET server_is_trashed = before.value FROM (
        SELECT i.value AS id, c.change ->> '$.kind' = 'restore' AS value, MIN(c.id)
        FROM changes c, json_each(c.undo, '$.changed') i
        WHERE c.sent_epoch IS NULL AND c.change ->> '$.kind' IN ('trash', 'restore') GROUP BY i.value) before
    WHERE assets.id = before.id;

    -- What changed elsewhere may have been lost under a change of the user's, so the next sync brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- Whether the server has the asset in the album, while is_shown says it with the queued changes on top.
    ALTER TABLE members ADD COLUMN on_server INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE members ADD COLUMN is_shown INTEGER NOT NULL DEFAULT 1;

    -- The oldest waiting change of an asset in an album tells what the server had before it.
    INSERT INTO members (collection, asset_id, on_server, is_shown)
    SELECT collection, asset_id, kind = 'remove_from_album', 0 FROM (
        SELECT 'album:' || (c.change ->> '$.album') AS collection, i.value AS asset_id, c.change ->> '$.kind' AS kind,
            MIN(c.id)
        FROM changes c, json_each(c.undo, '$.changed') i
        WHERE c.sent_epoch IS NULL AND c.change ->> '$.kind' IN ('add_to_album', 'remove_from_album')
        GROUP BY 1, 2)
    WHERE true
    ON CONFLICT (collection, asset_id) DO UPDATE SET on_server = excluded.on_server;

    -- What changed elsewhere may have been lost under a change of the user's, so the next sync brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The people of an Elea account: the library each belongs to, none for one of Immich, and the face to show.
    ALTER TABLE people ADD COLUMN library_id TEXT;
    ALTER TABLE people ADD COLUMN cover_face_id TEXT;
    -- What the server has, while the columns without the prefix show it with the queued changes on top, which may also
    -- have made the person. Of Immich, which takes no changes, only those without the prefix count.
    ALTER TABLE people ADD COLUMN server_name TEXT NOT NULL DEFAULT '';
    ALTER TABLE people ADD COLUMN server_is_hidden INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE people ADD COLUMN server_cover_face_id TEXT;
    ALTER TABLE people ADD COLUMN on_server INTEGER NOT NULL DEFAULT 1;

    -- The box is in fractions of the asset's width and height.
    CREATE TABLE faces (
        id TEXT PRIMARY KEY,
        asset_id TEXT NOT NULL,
        person_id TEXT,
        server_person_id TEXT,
        left REAL NOT NULL,
        top REAL NOT NULL,
        width REAL NOT NULL,
        height REAL NOT NULL
    ) STRICT;
    CREATE INDEX faces_by_asset ON faces (asset_id);
    CREATE INDEX faces_by_person ON faces (person_id);
    CREATE INDEX faces_changed_here ON faces (id) WHERE person_id IS NOT server_person_id;

    -- The sync left them out until now, so the next one brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- Where the server has a face, while the columns without the prefix show it with the queued changes on top, which
    -- may also have added it. Whether a user drew it is known only of those drawn here.
    ALTER TABLE faces ADD COLUMN server_left REAL NOT NULL DEFAULT 0;
    ALTER TABLE faces ADD COLUMN server_top REAL NOT NULL DEFAULT 0;
    ALTER TABLE faces ADD COLUMN server_width REAL NOT NULL DEFAULT 0;
    ALTER TABLE faces ADD COLUMN server_height REAL NOT NULL DEFAULT 0;
    ALTER TABLE faces ADD COLUMN on_server INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE faces ADD COLUMN is_drawn INTEGER NOT NULL DEFAULT 0;
    UPDATE faces SET server_left = left, server_top = top, server_width = width, server_height = height;
    CREATE INDEX faces_added_here ON faces (id) WHERE on_server = 0;
    CREATE INDEX faces_moved_here ON faces (id)
        WHERE left != server_left OR top != server_top OR width != server_width OR height != server_height;

    -- Faces a queued change says are none, set aside until the server has it.
    CREATE TABLE dismissed_faces (
        id TEXT PRIMARY KEY,
        asset_id TEXT NOT NULL,
        person_id TEXT,
        server_person_id TEXT,
        left REAL NOT NULL,
        top REAL NOT NULL,
        width REAL NOT NULL,
        height REAL NOT NULL,
        server_left REAL NOT NULL,
        server_top REAL NOT NULL,
        server_width REAL NOT NULL,
        server_height REAL NOT NULL,
        on_server INTEGER NOT NULL,
        is_drawn INTEGER NOT NULL
    ) STRICT;

    -- Names the turn and crop of the picture an asset shows, which the places of its faces are in; null for its file as
    -- it is. The sync left it out until now, so the next one brings everything again.
    ALTER TABLE assets ADD COLUMN geometry_id TEXT;
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The settings a photo shows instead of its file, as JSON, with the queued changes on top; server_edit are those the
    -- server has and drawn_edit those of the picture it shows, named by rendering_id. While edit differs from
    -- drawn_edit, the picture is made here: made tells its versions apart and is 0 otherwise.
    ALTER TABLE assets ADD COLUMN edit TEXT;
    ALTER TABLE assets ADD COLUMN server_edit TEXT;
    ALTER TABLE assets ADD COLUMN drawn_edit TEXT;
    ALTER TABLE assets ADD COLUMN rendering_id TEXT;
    ALTER TABLE assets ADD COLUMN edit_state TEXT;
    ALTER TABLE assets ADD COLUMN made INTEGER NOT NULL DEFAULT 0;
    -- Of the server's picture, while ratio is that of what is shown.
    ALTER TABLE assets ADD COLUMN server_ratio REAL NOT NULL DEFAULT 1;
    UPDATE assets SET server_ratio = ratio;
    -- Of the file the photo is shown from, in pixels as displayed, as far as they are known.
    ALTER TABLE assets ADD COLUMN file_id TEXT;
    ALTER TABLE assets ADD COLUMN file_width INTEGER;
    ALTER TABLE assets ADD COLUMN file_height INTEGER;
    ALTER TABLE assets ADD COLUMN file_thumbhash TEXT;
    -- The file as it was taken and its MIME type, where the photo came with an edit made of it elsewhere.
    ALTER TABLE assets ADD COLUMN untouched_id TEXT;
    ALTER TABLE assets ADD COLUMN untouched_type TEXT;
    CREATE INDEX assets_edited_here ON assets (id) WHERE edit IS NOT server_edit;

    -- The sync left them out until now, so the next one brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The region of the city, and what both are called in German where either has another name there. Places are told
    -- apart by city alone.
    ALTER TABLE assets ADD COLUMN region TEXT;
    ALTER TABLE assets ADD COLUMN city_de TEXT;
    ALTER TABLE assets ADD COLUMN region_de TEXT;

    -- The sync left them out until now, so the next one brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The settings of edits now hold the look or preset laid on the photo as style. The sync left it out until now, so the
    -- next one brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1;
",
    r"
    -- The user's presets as the server last sent them, in its order.
    CREATE TABLE presets (
        position INTEGER PRIMARY KEY,
        preset TEXT NOT NULL
    ) STRICT;
",
    r"
    -- The order the user chose for an album on this computer: oldest, newest or added.
    CREATE TABLE album_orders (
        album_id TEXT PRIMARY KEY,
        shown_by TEXT NOT NULL
    ) STRICT, WITHOUT ROWID;
",
    r"
    -- The albums as the server lists them: the user's own and those shared with them. The sync knows only the former, and
    -- not who else is in them.
    CREATE TABLE online_albums (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        role TEXT NOT NULL,
        owner TEXT NOT NULL,
        members INTEGER NOT NULL,
        is_smart INTEGER NOT NULL,
        lacks_criteria INTEGER NOT NULL,
        count INTEGER NOT NULL,
        newest_at INTEGER,
        cover_asset_id TEXT,
        cover_thumbhash TEXT,
        is_cover_in_library INTEGER NOT NULL,
        is_cover_chosen INTEGER NOT NULL,
        -- When what is in it was read, if ever, and whether the list says that something changed since.
        read_at INTEGER,
        is_stale INTEGER NOT NULL DEFAULT 0
    ) STRICT, WITHOUT ROWID;
    -- What is in them beyond the sync. An asset outside the libraries of the user has its key from the number, which is
    -- never used again.
    CREATE TABLE online_entries (
        number INTEGER PRIMARY KEY AUTOINCREMENT,
        album_id TEXT NOT NULL REFERENCES online_albums (id) ON DELETE CASCADE,
        asset_id TEXT NOT NULL,
        -- 0 for the cover of an album that is not read, and for what the user took out until the album is read again.
        is_listed INTEGER NOT NULL,
        -- 0 while a queued change takes it out.
        is_shown INTEGER NOT NULL DEFAULT 1,
        in_library INTEGER NOT NULL,
        added_by TEXT,
        can_remove INTEGER NOT NULL DEFAULT 0,
        can_save INTEGER NOT NULL DEFAULT 0,
        is_video INTEGER NOT NULL DEFAULT 0,
        is_live INTEGER NOT NULL DEFAULT 0,
        -- The wall clock where it was taken. Without one, it follows the entry before.
        taken_at INTEGER NOT NULL DEFAULT 0,
        is_dated INTEGER NOT NULL DEFAULT 0,
        width INTEGER,
        height INTEGER,
        duration_ms INTEGER,
        thumbhash TEXT,
        color INTEGER NOT NULL,
        -- 0 for the one added last; null until the server told.
        added_place INTEGER,
        UNIQUE (album_id, asset_id)
    ) STRICT;
    CREATE INDEX online_entries_by_asset ON online_entries (asset_id);
",
    r"
    -- What the asset is besides its kind, by the bits of collections::Trait; null as long as it came from a server that did
    -- not tell. When the user last edited it, null when it shows no edit.
    ALTER TABLE assets ADD COLUMN traits INTEGER;
    ALTER TABLE assets ADD COLUMN own_edit_at INTEGER;
    ALTER TABLE assets ADD COLUMN server_own_edit_at INTEGER;
    CREATE INDEX assets_untold ON assets (key) WHERE traits IS NULL AND library_id IS NOT NULL;
    DROP INDEX assets_edited_here;
    CREATE INDEX assets_edited_here ON assets (id)
        WHERE edit IS NOT server_edit OR own_edit_at IS NOT server_own_edit_at;

    -- Whether the server was found to tell the traits; null before it was asked. Once it does, a resync brings them.
    ALTER TABLE sync_state ADD COLUMN tells_collections INTEGER;

    -- When the edits in the queue were made nobody noted; that they wait still means that they are recent.
    UPDATE changes SET change = json_set(change, '$.photos', json((
        SELECT json_group_array(json_set(p.value, '$.own_edit_at', unixepoch())) FROM json_each(change, '$.photos') p)))
    WHERE change ->> '$.kind' = 'edit' AND change ->> '$.request.edit' != 'undo';
",
    r"
    -- What the server said, of which users correct what photos show.
    ALTER TABLE assets ADD COLUMN server_traits INTEGER;
    UPDATE assets SET server_traits = traits;
    -- Whether the server has ever told what a photo shows, and whether everything it has is here, which it is not either
    -- while all of it comes anew.
    ALTER TABLE sync_state ADD COLUMN tells_contents INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE sync_state ADD COLUMN is_complete INTEGER NOT NULL DEFAULT 0;

    -- The sync left that out until now, so the next one brings everything again.
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1 WHERE cursor IS NOT NULL;
",
    r"
    -- What the user pinned, as JSON in the form of the API and without what is queued; no row when the server is not known
    -- to have pins.
    CREATE TABLE pins (list TEXT NOT NULL) STRICT;

    -- The GeoNames id of the place, which is told apart by its city here. The next sync brings everything again for it.
    ALTER TABLE assets ADD COLUMN place_id INTEGER;
    CREATE INDEX assets_by_place ON assets (place_id) WHERE place_id IS NOT NULL;
    DELETE FROM resync_seen;
    UPDATE sync_state SET cursor = NULL, resyncing = 1 WHERE cursor IS NOT NULL;
",
];

/// The key of the first asset of an empty store, which [`Store::clear`] moves on; null for any other, which gets the
/// next.
const FIRST_KEY: &str = "(SELECT key FROM first_key WHERE NOT EXISTS (SELECT 1 FROM assets))";

/// Queries whose results are kept, so going back to an earlier search needs no new one.
const KEPT_SEARCHES: u32 = 10;

/// Everything one refresh read from the server, applied as a whole.
#[derive(Debug, Default)]
pub(crate) struct Snapshot {
    pub assets: Vec<TimelineAsset>,
    pub albums: Vec<Album>,
    pub people: Vec<Person>,
    pub memories: Vec<Memory>,
}

/// Collections whose members are fetched separately from the rest of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Collection<'a> {
    Album(&'a str),
    Person(&'a str),
}

impl Collection<'_> {
    pub fn key(self) -> String {
        match self {
            Self::Album(id) => format!("album:{id}"),
            Self::Person(id) => format!("person:{id}"),
        }
    }
}

/// The SQLite database holding the local copy of the library. Writes and reads use separate
/// connections, so the UI can read while a refresh is being applied.
#[derive(Debug)]
pub(crate) struct Store {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
    /// For what takes long in a large library, so that nothing else waits for it.
    slow_reader: Mutex<Connection>,
    /// Counts refreshes, so a refresh knows which sent changes it already reflects.
    epoch: AtomicI64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut writer = Connection::open(path)?;
        configure(&writer)?;
        migrate(&mut writer)?;
        // Epochs restart with the process; the next refresh reflects whatever was sent before.
        writer.execute("UPDATE changes SET sent_epoch = 0 WHERE sent_epoch IS NOT NULL", [])?;
        writer.execute_batch("CREATE TEMP TABLE first_key AS SELECT 1 AS key")?;
        let reader = || {
            let reader = Connection::open(path)?;
            configure(&reader)?;
            Ok::<_, Error>(Mutex::new(reader))
        };
        Ok(Self { writer: Mutex::new(writer), reader: reader()?, slow_reader: reader()?, epoch: AtomicI64::new(0) })
    }

    /// Marks the start of a refresh; pass the result to [`Store::apply`].
    pub fn begin_refresh(&self) -> i64 {
        self.epoch.fetch_add(1, Ordering::SeqCst)
    }

    /// Replaces the library with what the server sent, keeping the local keys of assets that
    /// stayed. Members of albums and people that still exist are kept. Changes the server did not
    /// have when the refresh began are applied again on top.
    pub fn apply(&self, snapshot: &Snapshot, epoch: i64) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        apply_assets(&transaction, &snapshot.assets)?;
        apply_albums(&transaction, &snapshot.albums)?;
        apply_people(&transaction, &snapshot.people)?;
        apply_memories(&transaction, &snapshot.memories)?;
        drop_changes(&transaction, "sent_epoch <= ?1", epoch)?;
        replay(&transaction)?;
        transaction.commit()?;
        Ok(())
    }

    /// Adds changes to the queue in order and applies them to the store, all or none.
    pub fn enqueue(&self, changes: &[Change]) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        insert_changes(&transaction, changes)?;
        transaction.commit()?;
        Ok(())
    }

    /// Queues the move of the assets with `keys` into the shared library, or back into the personal one of `user`, in
    /// parts of at most `most`. Refused as a whole when the server would refuse one: without a shared library, from the
    /// trash, or back when someone else added it. Those there already are left out of what moved.
    pub fn enqueue_move(&self, keys: &[i64], shared: bool, user: &str, most: usize) -> Result<Moved> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        if !shared_library_exists(&transaction)? {
            return Err(Error::NotMember);
        }
        let mut moved = Moved { keys: Vec::new(), reversible: true };
        let mut ids = Vec::new();
        {
            let mut select = transaction.prepare_cached(
                "SELECT a.id, l.kind = 'shared', a.is_trashed, a.owner_id = ?2 FROM assets a
                 JOIN libraries l ON l.id = a.library_id WHERE a.key = ?1",
            )?;
            for &key in keys {
                let row = select
                    .query_row(params![key, user], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                    .optional()?;
                let Some((id, is_shared, is_trashed, is_own)): Option<(String, bool, bool, bool)> = row else {
                    continue;
                };
                if is_shared == shared {
                    continue;
                }
                if is_trashed || !(shared || is_own) {
                    return Err(Error::Unmovable);
                }
                moved.reversible &= !shared || is_own;
                moved.keys.push(key);
                ids.push(id);
            }
        }
        if !ids.is_empty() {
            insert_changes(&transaction, &Change::Move { ids, shared }.split(most))?;
        }
        transaction.commit()?;
        Ok(moved)
    }

    /// Which libraries the assets with `keys` are in, and whether `user` may take the shared ones back.
    pub fn whereabouts(&self, keys: &[i64], user: &str) -> Result<Whereabouts> {
        let connection = lock(&self.reader);
        let keys = serde_json::Value::from(keys).to_string();
        Ok(connection
            .prepare_cached(
                "SELECT IFNULL(MAX(l.kind = 'personal'), 0), IFNULL(MAX(l.kind = 'shared'), 0),
                    IFNULL(MAX(l.kind = 'shared' AND a.owner_id != ?2), 0)
                 FROM json_each(?1) k JOIN assets a ON a.key = k.value JOIN libraries l ON l.id = a.library_id",
            )?
            .query_row([&keys, user], |row| {
                Ok(Whereabouts { personal: row.get(0)?, shared: row.get(1)?, others: row.get(2)? })
            })?)
    }

    /// The id a queued change is sent to an Elea server under. Made and kept before it is first sent, so every retry,
    /// also after a crash, carries the same.
    pub fn command_id(&self, id: i64) -> Result<Uuid> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        transaction.execute(
            "UPDATE changes SET command_id = ?2 WHERE id = ?1 AND command_id IS NULL",
            params![id, Uuid::now_v7().to_string()],
        )?;
        let text: String =
            transaction.query_row("SELECT command_id FROM changes WHERE id = ?1", [id], |row| row.get(0))?;
        transaction.commit()?;
        Uuid::parse_str(&text).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into()).into()
        })
    }

    /// The oldest change the server does not have yet, with its place in the queue.
    pub fn next_change(&self) -> Result<Option<(i64, Change)>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT id, change FROM changes WHERE sent_epoch IS NULL ORDER BY id LIMIT 1")?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    /// Records that the server has the change. It stays in the queue until a refresh that began
    /// after this reflects it.
    pub fn complete(&self, id: i64) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let change: Option<Change> = transaction
            .query_row(
                "UPDATE changes SET sent_epoch = ?2 WHERE id = ?1 RETURNING change",
                params![id, self.epoch.load(Ordering::SeqCst)],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(change) = change {
            change.settle(&transaction)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Takes the assets in `gone` out of a queued change of several. They show as the server has them, unless the change
    /// was to take them away. False when it names none of them or nothing else; then it stays as it is.
    pub fn leave_out(&self, id: i64, gone: &[Uuid]) -> Result<bool> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let queued: Option<(Change, Undo)> = transaction
            .query_row("SELECT change, undo FROM changes WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((change, mut undo)) = queued else { return Ok(false) };
        let Some(left) = change.without(gone) else { return Ok(false) };
        if change.removes() {
            undo.forget(|id, _| Ok(Uuid::parse_str(id).is_ok_and(|id| gone.contains(&id))))?;
        } else {
            show_as_on_the_server(&transaction, "id = ?1", id)?;
        }
        transaction.execute("UPDATE changes SET change = ?2, undo = ?3 WHERE id = ?1", params![id, left, undo])?;
        replay(&transaction)?;
        transaction.commit()?;
        Ok(true)
    }

    /// Undoes a change the server rejected and removes it from the queue; the changes after it
    /// keep their effect.
    pub fn reject(&self, id: i64) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let rejected: Option<Undo> =
            transaction.query_row("SELECT undo FROM changes WHERE id = ?1", [id], |row| row.get(0)).optional()?;
        if let Some(undo) = rejected {
            undo.restore(&transaction)?;
            for dependent in people::dependents(&transaction, id)? {
                transaction.execute("DELETE FROM changes WHERE id = ?1", [dependent])?;
            }
            drop_changes(&transaction, "id = ?1", id)?;
            replay(&transaction)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// How many changes have not reached the server yet.
    pub fn pending_changes(&self) -> Result<u32> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT COUNT(*) FROM changes WHERE sent_epoch IS NULL")?
            .query_row([], |row| row.get(0))?)
    }

    /// The description the user gave an asset that has not reached the server yet.
    pub fn pending_description(&self, asset_id: &str) -> Result<Option<String>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached(
                "SELECT change ->> '$.description' FROM changes
                 WHERE sent_epoch IS NULL AND change ->> '$.kind' = 'describe' AND change ->> '$.id' = ?1
                 ORDER BY id DESC LIMIT 1",
            )?
            .query_row([asset_id], |row| row.get(0))
            .optional()?)
    }

    /// The server ids of the assets with the given keys; keys not in the library are left out.
    pub fn asset_ids(&self, keys: &[i64]) -> Result<Vec<String>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached("SELECT id FROM assets WHERE key = ?1")?;
        let mut ids = Vec::with_capacity(keys.len());
        for &key in keys {
            if let Some(id) = statement.query_row([key], |row| row.get(0)).optional()? {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// The server ids of every asset in the trash that `user` may delete for good: all of them on Immich; on Elea those
    /// of the personal library and those the user added to the shared library.
    pub fn trashed_ids(&self, user: &str) -> Result<Vec<String>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(
            "SELECT a.id FROM assets a LEFT JOIN libraries l ON l.id = a.library_id
             WHERE a.is_trashed = 1 AND (l.kind IS NOT 'shared' OR a.owner_id = ?1)",
        )?;
        let ids = statement.query_map([user], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// Whether the user is a member of a shared library.
    pub fn has_shared_library(&self) -> Result<bool> {
        let connection = lock(&self.reader);
        shared_library_exists(&connection)
    }

    pub fn shared_library_id(&self) -> Result<Option<String>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT id FROM libraries WHERE kind = 'shared'")?
            .query_row([], |row| row.get(0))
            .optional()?)
    }

    /// The shared library `user` is a member of.
    pub fn shared_library(&self, user: &str) -> Result<Option<SharedLibrary>> {
        let connection = lock(&self.reader);
        let library: Option<(String, Option<String>)> = connection
            .prepare_cached("SELECT id, name FROM libraries WHERE kind = 'shared'")?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((id, name)) = library else { return Ok(None) };
        let members = connection
            .prepare_cached(
                "SELECT u.name, m.user_id = ?2 FROM library_members m JOIN users u ON u.id = m.user_id
                 WHERE m.library_id = ?1 ORDER BY m.position",
            )?
            .query_map([&id, user], |row| Ok(Member { name: row.get(0)?, is_user: row.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(SharedLibrary { name: name.unwrap_or_default(), members }))
    }

    /// Which library an asset is in and who added it; `None` for an Immich asset.
    pub fn origin(&self, key: i64) -> Result<Option<AssetOrigin>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached(
                "SELECT l.kind = 'shared', l.name, u.name FROM assets a
                 JOIN libraries l ON l.id = a.library_id LEFT JOIN users u ON u.id = a.owner_id
                 WHERE a.key = ?1",
            )?
            .query_row([key], |row| {
                Ok(AssetOrigin { shared: row.get(0)?, library_name: row.get(1)?, contributor: row.get(2)? })
            })
            .optional()?)
    }

    pub fn set_members(&self, collection: Collection<'_>, asset_ids: &[String], now: i64) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let key = collection.key();
        transaction.execute("DELETE FROM members WHERE collection = ?1", [&key])?;
        {
            let mut insert =
                transaction.prepare("INSERT OR IGNORE INTO members (collection, asset_id) VALUES (?1, ?2)")?;
            for id in asset_ids {
                insert.execute(params![key, id])?;
            }
        }
        let table = match collection {
            Collection::Album(_) => "albums",
            Collection::Person(_) => "people",
        };
        let id = match collection {
            Collection::Album(id) | Collection::Person(id) => id,
        };
        transaction.execute(&format!("UPDATE {table} SET members_updated_at = ?1 WHERE id = ?2"), params![now, id])?;
        replay(&transaction)?;
        transaction.commit()?;
        Ok(())
    }

    /// Keeps what the server found for `query`, dropping the results of the oldest queries.
    pub fn set_search_results(&self, query: &str, asset_ids: &[String], now: i64) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM search_results WHERE query = ?1", [query])?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO search_results (query, position, asset_id, searched_at) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (position, id) in (0_i64..).zip(asset_ids) {
                insert.execute(params![query, position, id, now])?;
            }
        }
        transaction.execute(
            "DELETE FROM search_results WHERE query NOT IN (
                SELECT query FROM search_results GROUP BY query ORDER BY MAX(searched_at) DESC LIMIT ?1)",
            [KEPT_SEARCHES],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// The keys of those assets among `ids` that are here, by their ids.
    pub fn keys_by_id(&self, ids: &[String]) -> Result<HashMap<String, i64>> {
        let connection = lock(&self.reader);
        let mut statement = connection
            .prepare_cached("SELECT a.id, a.key FROM assets a WHERE a.id IN (SELECT value FROM json_each(?1))")?;
        let keys = statement.query_map([json_list(ids)], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(keys.collect::<rusqlite::Result<_>>()?)
    }

    /// The user's presets as the server last sent them.
    pub fn presets(&self) -> Result<Vec<Value>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached("SELECT preset FROM presets ORDER BY position")?;
        let presets = statement.query_map([], |row| from_json(row.get_ref(0)?).map_err(Into::into))?;
        presets.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Replaces the presets. Whether they are others than before.
    pub fn set_presets(&self, presets: &[Value]) -> Result<bool> {
        if self.presets()? == presets {
            return Ok(false);
        }
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM presets", [])?;
        for preset in presets {
            transaction.execute("INSERT INTO presets (preset) VALUES (?1)", [preset.to_string()])?;
        }
        transaction.commit()?;
        Ok(true)
    }

    /// Empties the store for another account. The app may still hold images of this one by their keys, so none of them
    /// is given again while it runs.
    pub fn clear(&self) -> Result<()> {
        let connection = lock(&self.writer);
        connection.execute_batch(
            "UPDATE first_key SET key = max(key, (SELECT IFNULL(MAX(key), 0) + 1 FROM assets));
             DELETE FROM changes; DELETE FROM search_results; DELETE FROM memory_assets; DELETE FROM memories;
             DELETE FROM members; DELETE FROM faces; DELETE FROM dismissed_faces; DELETE FROM people;
             DELETE FROM albums; DELETE FROM album_orders; DELETE FROM online_albums; DELETE FROM assets;
             DELETE FROM presets; DELETE FROM pins; DELETE FROM resources; DELETE FROM stacks; DELETE FROM libraries; DELETE FROM users;
             DELETE FROM resync_seen;
             UPDATE sync_state SET cursor = NULL, resyncing = 0, tells_collections = NULL, tells_contents = 0,
                is_complete = 0;",
        )?;
        Ok(())
    }

    /// The assets of a scope in display order, newest first, from the libraries the filter lets through. Albums show
    /// all their assets, in an order of their own. Where the library shows stacks, each comes once.
    pub fn timeline(&self, scope: &Scope, filter: LibraryFilter, now: i64) -> Result<Vec<AssetRow>> {
        if let Some(condition) = stacks::condition(scope, LibraryFilter::clause_once, filter, now) {
            return self.view(scope, &condition);
        }
        let libraries = filter.clause();
        let (sql, parameter): (String, Option<String>) = match scope {
            Scope::Trash => {
                (format!("SELECT {COLUMNS} FROM assets a WHERE a.is_trashed = 1 {libraries} {BY_TIME}"), None)
            }
            Scope::Album(id) => return self.album(id),
            Scope::Memory(id) => (
                format!(
                    "SELECT {COLUMNS} FROM assets a JOIN memory_assets m ON m.asset_id = a.id
                     WHERE m.memory_id = ?1 AND a.is_trashed = 0 ORDER BY m.position"
                ),
                Some(id.clone()),
            ),
            Scope::Search(query) => return self.found(query),
            // The others are views; notices are not stored, and the library asks for their assets with
            // `trashed_among`.
            _ => return Ok(Vec::new()),
        };
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(&sql)?;
        let rows = match parameter {
            Some(parameter) => statement.query_map([parameter], asset_row)?.collect::<rusqlite::Result<Vec<_>>>()?,
            None => statement.query_map([], asset_row)?.collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(rows)
    }

    /// The assets that meet `condition`, with each stack once.
    fn view(&self, scope: &Scope, condition: &str) -> Result<Vec<AssetRow>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(&view_sql(scope, condition))?;
        let mut rows = match stacks::parameter(scope) {
            Some(parameter) => statement.query(&[parameter])?,
            None => statement.query([])?,
        };
        let is_placed = placed(scope).is_some();
        let time = |row: &rusqlite::Row<'_>| if is_placed { row.get(stacks::NEXT_COLUMN).map(Some) } else { Ok(None) };
        let assets = stacks::once_each(&mut rows, time)?.into_iter();
        Ok(assets.map(|(asset, time)| AssetRow { placed_time: time.unwrap_or(asset.local_time), ..asset }).collect())
    }

    /// What the server found for `query`, best match first, with a stack as its best match.
    fn found(&self, query: &str) -> Result<Vec<AssetRow>> {
        let connection = lock(&self.reader);
        // The server searches both libraries.
        let mut stacks = stacks::Stacks::of_the_library(&connection, LibraryFilter::All)?;
        let mut statement = connection.prepare_cached(&format!(
            "SELECT {COLUMNS}, {STACK_COLUMNS} FROM assets a JOIN search_results s ON s.asset_id = a.id
             WHERE s.query = ?1 AND a.is_trashed = 0 AND a.visibility IN ('timeline', 'archive')
             ORDER BY s.position"
        ))?;
        stacks.by_the_first(&mut statement.query([query])?)
    }

    /// The assets among `ids` that are in the trash, as the trash shows them.
    pub fn trashed_among(&self, ids: &[String]) -> Result<Vec<AssetRow>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM assets a WHERE a.is_trashed = 1 AND a.id IN (SELECT value FROM json_each(?1))
             {BY_TIME}"
        ))?;
        let rows = statement.query_map([json_list(ids)], asset_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The keys of the assets among `ids` that are in the trash, in the order of `ids`.
    pub fn trashed_keys(&self, ids: &[String]) -> Result<Vec<i64>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(
            "SELECT a.key FROM json_each(?1) i JOIN assets a ON a.id = i.value WHERE a.is_trashed = 1 ORDER BY i.key",
        )?;
        let keys = statement.query_map([json_list(ids)], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(keys)
    }

    /// The keys of the assets with these ids, in the same order; those not in the library are left out.
    pub fn keys_of(&self, ids: &[String]) -> Result<Vec<i64>> {
        let connection = lock(&self.reader);
        let mut statement = connection
            .prepare_cached("SELECT a.key FROM json_each(?1) i JOIN assets a ON a.id = i.value ORDER BY i.key")?;
        let keys = statement.query_map([json_list(ids)], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(keys)
    }

    pub fn asset_id(&self, key: i64) -> Result<Option<String>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT id FROM assets WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?)
    }

    /// The [`AssetRow::version`] of an asset; `None` when it is not there.
    pub fn version(&self, key: i64) -> Result<Option<u32>> {
        if let Some(seen) = self.seen_asset(key)? {
            return Ok(Some(rendition_version(seen.thumbhash.as_deref())));
        }
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT thumbhash, made FROM assets WHERE key = ?1")?
            .query_row([key], |row| Ok(edits::shown_version(row.get_ref(0)?.as_str_or_null()?, row.get(1)?)))
            .optional()?)
    }

    /// `None` when the asset is not there.
    pub fn is_trashed(&self, key: i64) -> Result<Option<bool>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT is_trashed FROM assets WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?)
    }

    pub fn is_video(&self, key: i64) -> Result<bool> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT is_video FROM assets WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?
            .unwrap_or(false))
    }

    /// The video of the asset when it is a Live Photo.
    pub fn live_video_id(&self, key: i64) -> Result<Option<String>> {
        let connection = lock(&self.reader);
        Ok(connection
            .prepare_cached("SELECT live_video_id FROM assets WHERE key = ?1 AND edit IS NULL")?
            .query_row([key], |row| row.get(0))
            .optional()?
            .flatten())
    }

    /// Cities of what the timeline shows from the libraries the filter lets through, the one with the most first.
    pub fn places(&self, filter: LibraryFilter) -> Result<Vec<PlaceSummary>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(&places_sql(filter))?;
        let assets =
            stacks::once_each(&mut statement.query([])?, |row| row.get::<_, Option<String>>(stacks::NEXT_COLUMN))?;
        // How many each city has, and its newest.
        let mut cities: HashMap<String, (u32, (i64, i64))> = HashMap::new();
        for (asset, city) in assets {
            let Some(city) = city.filter(|city| !city.is_empty()) else { continue };
            let (count, newest) = cities.entry(city).or_default();
            let this = (asset.local_time, asset.key);
            *newest = if *count == 0 { this } else { this.max(*newest) };
            *count += 1;
        }
        let mut cover = connection.prepare_cached(
            "SELECT country, country_code, latitude, longitude, region, city_de, region_de FROM assets WHERE key = ?1",
        )?;
        let mut places = cities
            .into_iter()
            .map(|(city, (count, (_, key)))| {
                cover.query_row([key], |row| {
                    let location = match (row.get(2)?, row.get(3)?) {
                        (Some(latitude), Some(longitude)) => Some(Location { latitude, longitude }),
                        _ => None,
                    };
                    Ok(PlaceSummary {
                        city,
                        region: row.get(4)?,
                        german: german(row, 5)?,
                        country: row.get(0)?,
                        country_code: row.get(1)?,
                        count,
                        cover: key,
                        location,
                    })
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        places.sort_unstable_by(|one, other| other.count.cmp(&one.count).then_with(|| one.city.cmp(&other.city)));
        Ok(places)
    }

    /// Memories of Immich due by `now` with assets in the library, the newest first.
    pub fn memories(&self, now: i64) -> Result<Vec<MemorySummary>> {
        let connection = lock(&self.reader);
        let mut statement = connection.prepare_cached(
            "SELECT m.id, m.kind, m.year, m.person_name, m.memory_at, COUNT(a.key),
                (SELECT a2.key FROM memory_assets ma2 JOIN assets a2 ON a2.id = ma2.asset_id
                 WHERE ma2.memory_id = m.id AND a2.is_trashed = 0 ORDER BY ma2.position LIMIT 1)
             FROM memories m
             JOIN memory_assets ma ON ma.memory_id = m.id
             JOIN assets a ON a.id = ma.asset_id AND a.is_trashed = 0
             WHERE m.memory_at <= ?1
             GROUP BY m.id ORDER BY m.memory_at DESC, m.year DESC",
        )?;
        let rows = statement.query_map([now], |row| {
            let kind = match row.get_ref(1)?.as_str()? {
                "on_this_day" => MemoryKind::OnThisDay,
                "birthday" => MemoryKind::Birthday,
                _ => MemoryKind::Other,
            };
            Ok(MemorySummary {
                id: row.get(0)?,
                kind,
                year: row.get(2)?,
                person_name: row.get(3)?,
                shown_at: row.get(4)?,
                shown_from: row.get(4)?,
                count: row.get(5)?,
                cover: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn place(&self, key: i64) -> Result<Option<CityNames>> {
        let connection = lock(&self.reader);
        let mut statement =
            connection.prepare_cached("SELECT city, city_de FROM assets WHERE key = ?1 AND city IS NOT NULL")?;
        Ok(statement.query_row([key], |row| Ok(CityNames { city: row.get(0)?, german: row.get(1)? })).optional()?)
    }
}

/// The German names of a place, the city in the column `index` and the region in the next.
fn german(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Option<PlaceNames>> {
    let city: Option<String> = row.get(index)?;
    city.map(|city| Ok(PlaceNames { city, region: row.get(index + 1)? })).transpose()
}

/// A row as [`COLUMNS`] reads it.
fn asset_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssetRow> {
    let flag =
        |index: usize, bit: u32| -> rusqlite::Result<u32> { Ok(if row.get::<_, bool>(index)? { bit } else { 0 }) };
    let local_time = row.get(1)?;
    Ok(AssetRow {
        key: row.get(0)?,
        local_time,
        placed_time: local_time,
        ratio: row.get(2)?,
        color: row.get(3)?,
        flags: flag(4, flags::FAVORITE)?
            | flag(5, flags::VIDEO)?
            | flag(6, flags::LIVE_PHOTO)?
            | flag(7, flags::ARCHIVED)?
            | flag(8, flags::TRASHED)?
            | flag(11, flags::SHARED)?
            | flag(12, flags::EDITED)?,
        duration_ms: row.get::<_, Option<u32>>(9)?.unwrap_or(0),
        version: edits::shown_version(row.get_ref(10)?.as_str_or_null()?, row.get(13)?),
        stack: 0,
    })
}

fn places_sql(filter: LibraryFilter) -> String {
    // A copy is left out where the place it was taken at shows the shared one, so each place counts what it shows.
    let same_place = format!("{} AND s.city IS (SELECT city FROM assets WHERE id = p.asset_id)", visible("s"));
    let (visible, once) = (visible("a"), filter.clause_once(&same_place));
    // So does a stack: what was taken of it in each city counts there as a stack of its own.
    let stacks = STACK_COLUMNS.replacen("a.stack_id", "a.stack_id || '/' || a.city", 1);
    format!("SELECT {COLUMNS}, {stacks}, a.city FROM assets a WHERE {visible} {once}")
}

/// As [`collections::placed`], for any scope.
fn placed(scope: &Scope) -> Option<&'static str> {
    match scope {
        Scope::Collection(collection) => collections::placed(*collection),
        _ => None,
    }
}

fn view_sql(scope: &Scope, condition: &str) -> String {
    let from = format!("FROM assets a WHERE {condition}");
    match placed(scope) {
        Some(placed) => {
            format!("SELECT {COLUMNS}, {STACK_COLUMNS}, {placed} {from} ORDER BY {placed} DESC, a.key DESC")
        }
        None => format!("SELECT {COLUMNS}, {STACK_COLUMNS} {from} {BY_TIME}"),
    }
}

/// Ids as a JSON array, for `json_each`.
fn json_list(ids: &[String]) -> String {
    serde_json::Value::from(ids).to_string()
}

fn lock(connection: &Mutex<Connection>) -> std::sync::MutexGuard<'_, Connection> {
    // A panic while holding the lock leaves SQLite consistent (transactions roll back on drop),
    // so the connection stays usable.
    connection.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn configure(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let current: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (version, migration) in (1_i64..).zip(MIGRATIONS).skip_while(|(version, _)| *version <= current) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(migration)?;
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
    }
    Ok(())
}

fn shared_library_exists(connection: &Connection) -> Result<bool> {
    Ok(connection
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM libraries WHERE kind = 'shared')")?
        .query_row([], |row| row.get(0))?)
}

fn insert_changes(transaction: &Transaction<'_>, changes: &[Change]) -> Result<()> {
    changes.iter().try_for_each(|change| insert_change(transaction, change, None))
}

/// Applies a change and queues it, to be sent under the id `command` or one made then.
fn insert_change(transaction: &Transaction<'_>, change: &Change, command: Option<Uuid>) -> Result<()> {
    let undo = change.apply(transaction)?;
    transaction.execute(
        "INSERT INTO changes (change, undo, command_id) VALUES (?1, ?2, ?3)",
        params![change, undo, command.map(|command| command.to_string())],
    )?;
    Ok(())
}

/// Drops the changes that meet a condition on their row and shows what they changed as the server has it. The changes
/// that stay must be applied again after it.
fn drop_changes(transaction: &Transaction<'_>, condition: &str, parameter: i64) -> Result<()> {
    show_as_on_the_server(transaction, condition, parameter)?;
    transaction.execute(&format!("DELETE FROM changes WHERE {condition}"), [parameter])?;
    Ok(())
}

/// Shows what the changes that meet a condition on their row changed as the server has it, which may be something else
/// since. The changes in the queue must be applied again after it.
fn show_as_on_the_server(transaction: &Transaction<'_>, condition: &str, parameter: i64) -> Result<()> {
    transaction.execute(
        &format!(
            "UPDATE assets SET is_favorite = server_is_favorite, visibility = server_visibility,
                is_trashed = server_is_trashed, library_id = server_library_id, traits = server_traits
             WHERE id IN (
                SELECT i.value FROM (SELECT change FROM changes WHERE {condition}) c, json_each(c.change, '$.ids') i)"
        ),
        [parameter],
    )?;
    transaction.execute(
        "UPDATE stacks SET key_asset_id = server_key_asset_id WHERE key_asset_id != server_key_asset_id",
        [],
    )?;
    transaction.execute("DELETE FROM members WHERE on_server = 0", [])?;
    transaction.execute("UPDATE members SET is_shown = 1 WHERE is_shown = 0", [])?;
    transaction.execute("UPDATE online_entries SET is_shown = 1 WHERE is_shown = 0", [])?;
    people::show_as_on_the_server(transaction)?;
    edits::show_as_on_the_server(transaction)?;
    Ok(())
}

/// Applies every change in the queue again, oldest first, over what the server sent.
fn replay(transaction: &Transaction<'_>) -> Result<()> {
    let changes: Vec<(i64, Change)> = transaction
        .prepare_cached("SELECT id, change FROM changes ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, change) in changes {
        let again = change.apply(transaction)?;
        if again.is_deletion() {
            let mut undo: Undo =
                transaction.query_row("SELECT undo FROM changes WHERE id = ?1", [id], |row| row.get(0))?;
            undo.renew(again);
            transaction.execute("UPDATE changes SET undo = ?2 WHERE id = ?1", params![id, undo])?;
        }
    }
    Ok(())
}

/// Leaves out of what refused deletions bring back the assets that are gone on the server, by their id and the library
/// it had them in.
fn forget_deleted(
    transaction: &Transaction<'_>,
    mut is_gone: impl FnMut(&str, Option<&str>) -> rusqlite::Result<bool>,
) -> rusqlite::Result<()> {
    let deletions: Vec<(i64, Undo)> = transaction
        .prepare_cached("SELECT id, undo FROM changes WHERE sent_epoch IS NULL AND change ->> '$.kind' = 'delete'")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, mut undo) in deletions {
        if undo.forget(&mut is_gone)? {
            transaction.execute("UPDATE changes SET undo = ?2 WHERE id = ?1", params![id, undo])?;
        }
    }
    Ok(())
}

fn apply_assets(transaction: &Transaction<'_>, assets: &[TimelineAsset]) -> Result<()> {
    transaction.execute_batch("CREATE TEMP TABLE IF NOT EXISTS seen (id TEXT PRIMARY KEY); DELETE FROM seen;")?;
    {
        let mut seen = transaction.prepare("INSERT OR IGNORE INTO seen (id) VALUES (?1)")?;
        let mut upsert = transaction.prepare(&format!(
            "INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, thumbhash, color, is_video,
                duration_ms, is_favorite, visibility, is_trashed, live_video_id, city, country, latitude, longitude,
                server_is_favorite, server_visibility, server_is_trashed, server_ratio, key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?11, ?12, ?13,
                ?6, {FIRST_KEY})
             ON CONFLICT (id) DO UPDATE SET owner_id = excluded.owner_id, taken_at = excluded.taken_at,
                utc_offset = excluded.utc_offset, uploaded_at = excluded.uploaded_at, ratio = excluded.ratio,
                thumbhash = excluded.thumbhash, color = excluded.color, is_video = excluded.is_video,
                duration_ms = excluded.duration_ms, is_favorite = excluded.is_favorite,
                visibility = excluded.visibility, is_trashed = excluded.is_trashed,
                live_video_id = excluded.live_video_id, city = excluded.city, country = excluded.country,
                latitude = excluded.latitude, longitude = excluded.longitude,
                server_is_favorite = excluded.server_is_favorite, server_visibility = excluded.server_visibility,
                server_is_trashed = excluded.server_is_trashed, server_ratio = excluded.server_ratio",
        ))?;
        for asset in assets {
            seen.execute([&asset.id])?;
            upsert.execute(params![
                asset.id,
                asset.owner_id,
                asset.taken_at.as_second(),
                asset.utc_offset_seconds,
                asset.uploaded_at.as_second(),
                asset.ratio,
                asset.thumbhash,
                average_color(asset.thumbhash.as_deref()),
                asset.kind == AssetKind::Video,
                asset.duration_ms.and_then(|duration| i64::try_from(duration).ok()),
                asset.is_favorite,
                visibility_name(asset.visibility),
                asset.is_trashed,
                asset.live_video_id,
                asset.city,
                asset.country,
                asset.location.map(|location| location.latitude),
                asset.location.map(|location| location.longitude),
            ])?;
        }
    }
    transaction.execute("DELETE FROM assets WHERE id NOT IN (SELECT id FROM seen)", [])?;
    {
        let mut unseen = transaction.prepare("SELECT NOT EXISTS (SELECT 1 FROM seen WHERE id = ?1)")?;
        forget_deleted(transaction, |id, _| unseen.query_row([id], |row| row.get(0)))?;
    }
    transaction.execute("DELETE FROM seen", [])?;
    Ok(())
}

fn apply_albums(transaction: &Transaction<'_>, albums: &[Album]) -> Result<()> {
    let mut upsert = transaction.prepare(
        "INSERT INTO albums (id, name, description, cover_id, asset_count, start_at, end_at, updated_at, shared)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, description = excluded.description,
            cover_id = excluded.cover_id, asset_count = excluded.asset_count, start_at = excluded.start_at,
            end_at = excluded.end_at, shared = excluded.shared,
            members_updated_at = CASE WHEN albums.updated_at = excluded.updated_at THEN albums.members_updated_at END,
            updated_at = excluded.updated_at",
    )?;
    for album in albums {
        upsert.execute(params![
            album.id,
            album.name,
            album.description,
            album.cover_asset_id,
            album.asset_count,
            album.start.map(jiff::Timestamp::as_second),
            album.end.map(jiff::Timestamp::as_second),
            album.updated_at.as_second(),
            album.shared,
        ])?;
    }
    let ids: HashSet<&str> = albums.iter().map(|album| album.id.as_str()).collect();
    remove_missing(transaction, "albums", "album", &ids)
}

fn apply_people(transaction: &Transaction<'_>, people: &[Person]) -> Result<()> {
    let mut upsert = transaction.prepare(
        "INSERT INTO people (id, name, is_hidden, is_favorite, birth_date, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, is_hidden = excluded.is_hidden,
            is_favorite = excluded.is_favorite, birth_date = excluded.birth_date, position = excluded.position",
    )?;
    for (position, person) in (0_i64..).zip(people) {
        upsert.execute(params![
            person.id,
            person.name,
            person.is_hidden,
            person.is_favorite,
            person.birth_date.map(|date| date.to_string()),
            position,
        ])?;
    }
    let ids: HashSet<&str> = people.iter().map(|person| person.id.as_str()).collect();
    remove_missing(transaction, "people", "person", &ids)
}

fn remove_missing(transaction: &Transaction<'_>, table: &str, collection: &str, keep: &HashSet<&str>) -> Result<()> {
    let existing: Vec<String> = transaction
        .prepare(&format!("SELECT id FROM {table}"))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in existing.iter().filter(|id| !keep.contains(id.as_str())) {
        transaction.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
        transaction.execute("DELETE FROM members WHERE collection = ?1", [format!("{collection}:{id}")])?;
    }
    Ok(())
}

fn apply_memories(transaction: &Transaction<'_>, memories: &[Memory]) -> Result<()> {
    transaction.execute("DELETE FROM memories", [])?;
    let mut insert = transaction
        .prepare("INSERT INTO memories (id, kind, memory_at, year, person_name) VALUES (?1, ?2, ?3, ?4, ?5)")?;
    let mut insert_asset =
        transaction.prepare("INSERT INTO memory_assets (memory_id, position, asset_id) VALUES (?1, ?2, ?3)")?;
    for memory in memories {
        let kind = match memory.kind {
            elea_immich::MemoryKind::OnThisDay => "on_this_day",
            elea_immich::MemoryKind::Birthday => "birthday",
            elea_immich::MemoryKind::Other => "other",
        };
        insert.execute(params![memory.id, kind, memory.memory_at.as_second(), memory.year, memory.person_name])?;
        for (position, asset_id) in (0_i64..).zip(&memory.asset_ids) {
            insert_asset.execute(params![memory.id, position, asset_id])?;
        }
    }
    Ok(())
}

fn visibility_name(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Timeline => "timeline",
        Visibility::Archive => "archive",
        Visibility::Hidden => "hidden",
        Visibility::Locked => "locked",
        Visibility::Unknown => "unknown",
    }
}

/// The version of an asset's thumbnail and preview. Servers compute the thumbhash from each thumbnail they make, so it
/// changes with the file the asset shows; FNV-1a keeps it stable across runs, since cached files are named by it.
pub(crate) fn rendition_version(thumbhash: Option<&str>) -> u32 {
    fnv1a(thumbhash.unwrap_or_default().bytes())
}

fn fnv1a(bytes: impl Iterator<Item = u8>) -> u32 {
    bytes.fold(0x811c_9dc5, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

/// The average colour a thumbhash encodes, or a neutral grey without one.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "channels are clamped to 0..=255")]
pub(crate) fn average_color(thumbhash: Option<&str>) -> u32 {
    const GREY: u32 = 0x00_28_28_28;
    let Some(bytes) = thumbhash.and_then(|hash| Base64::decode_vec(hash).ok()) else {
        return GREY;
    };
    let Ok((r, g, b, _)) = thumbhash::thumb_hash_to_average_rgba(&bytes) else {
        return GREY;
    };
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(r) << 16) | (channel(g) << 8) | channel(b)
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use elea_editing::Settings;
    use elea_immich::{AssetKind, MemoryKind};
    use elea_protocol::{Collection as PhotoCollection, PhotoContent};
    use jiff::Timestamp;
    use serde_json::json;

    use super::*;
    use crate::changes::{Change, EditRequest};
    use crate::elea::sync::SyncedPage;
    use crate::store::mirror::SyncState;

    fn asset(id: &str, taken: &str) -> TimelineAsset {
        TimelineAsset {
            id: id.to_owned(),
            owner_id: "owner".to_owned(),
            taken_at: Timestamp::from_str(taken).expect("timestamp"),
            utc_offset_seconds: 3600,
            uploaded_at: Timestamp::from_str(taken).expect("timestamp"),
            ratio: 1.5,
            thumbhash: None,
            kind: AssetKind::Image,
            duration_ms: None,
            is_favorite: false,
            is_trashed: false,
            visibility: Visibility::Timeline,
            live_video_id: None,
            city: Some("Esslingen".to_owned()),
            country: Some("Germany".to_owned()),
            location: Some(Location { latitude: 48.7, longitude: 9.3 }),
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = Store::open(&directory.path().join("library.sqlite3")).expect("store");
        (directory, store)
    }

    fn keys(rows: &[AssetRow]) -> Vec<i64> {
        rows.iter().map(|row| row.key).collect()
    }

    #[test]
    fn orders_by_local_time_and_keeps_keys_across_refreshes() {
        let (_directory, store) = store();
        let older = asset("a", "2026-01-01T10:00:00Z");
        let mut newer = asset("b", "2026-01-01T12:00:00Z");
        newer.utc_offset_seconds = -5 * 3600;
        store.apply(&Snapshot { assets: vec![older.clone(), newer.clone()], ..Snapshot::default() }, 0).expect("apply");

        let rows = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
        assert_eq!(rows.len(), 2);
        // 10:00 UTC at +1 is 11:00 local, later than 12:00 UTC at -5, which is 07:00 local.
        assert_eq!(store.asset_id(rows[0].key).expect("id").as_deref(), Some("a"));
        assert_eq!(rows[0].local_time, Timestamp::from_str("2026-01-01T11:00:00Z").expect("t").as_second());

        let before = keys(&rows);
        newer.is_favorite = true;
        store.apply(&Snapshot { assets: vec![newer, older], ..Snapshot::default() }, 0).expect("apply again");
        let after = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
        assert_eq!(keys(&after), before);
        assert_eq!(after[1].flags & flags::FAVORITE, flags::FAVORITE);
    }

    #[test]
    fn removes_what_the_server_no_longer_has() {
        let (_directory, store) = store();
        let snapshot = Snapshot {
            assets: vec![asset("a", "2026-01-01T10:00:00Z"), asset("b", "2026-01-02T10:00:00Z")],
            ..Snapshot::default()
        };
        store.apply(&snapshot, 0).expect("apply");
        store
            .apply(&Snapshot { assets: vec![asset("a", "2026-01-01T10:00:00Z")], ..Snapshot::default() }, 0)
            .expect("apply");
        let rows = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
        assert_eq!(rows.len(), 1);
        assert_eq!(store.asset_id(rows[0].key).expect("id").as_deref(), Some("a"));
    }

    #[test]
    fn scopes_select_the_right_assets() {
        let (_directory, store) = store();
        let plain = asset("plain", "2026-01-01T10:00:00Z");
        let mut favorite = asset("favorite", "2026-01-02T10:00:00Z");
        favorite.is_favorite = true;
        let mut video = asset("video", "2026-01-03T10:00:00Z");
        video.kind = AssetKind::Video;
        video.duration_ms = Some(7189);
        let mut archived = asset("archived", "2026-01-04T10:00:00Z");
        archived.visibility = Visibility::Archive;
        archived.is_favorite = true;
        let mut trashed = asset("trashed", "2026-01-05T10:00:00Z");
        trashed.is_trashed = true;
        let mut hidden = asset("hidden", "2026-01-06T10:00:00Z");
        hidden.visibility = Visibility::Locked;
        let mut elsewhere = asset("elsewhere", "2026-01-07T10:00:00Z");
        elsewhere.city = Some("Lisbon".to_owned());
        let assets = vec![plain, favorite, video, archived, trashed, hidden, elsewhere];
        store.apply(&Snapshot { assets, ..Snapshot::default() }, 0).expect("apply");

        let ids = |scope: Scope| -> Vec<String> {
            let rows = store.timeline(&scope, LibraryFilter::All, 0).expect("timeline");
            rows.iter().map(|row| store.asset_id(row.key).expect("id").expect("known")).collect()
        };
        assert_eq!(ids(Scope::Library), ["elsewhere", "video", "favorite", "plain"]);
        assert_eq!(ids(Scope::Favorites), ["archived", "favorite"]);
        assert_eq!(ids(Scope::Collection(PhotoCollection::Videos)), ["video"]);
        assert_eq!(ids(Scope::Archive), ["archived"]);
        assert_eq!(ids(Scope::Trash), ["trashed"]);
        assert_eq!(ids(Scope::Place("Lisbon".to_owned())), ["elsewhere"]);

        let video =
            store.timeline(&Scope::Collection(PhotoCollection::Videos), LibraryFilter::All, 0).expect("videos")[0];
        assert_eq!(video.flags & flags::VIDEO, flags::VIDEO);
        assert_eq!(video.duration_ms, 7189);
        let archived = store.timeline(&Scope::Archive, LibraryFilter::All, 0).expect("archive")[0];
        assert_eq!(archived.flags & flags::ARCHIVED, flags::ARCHIVED);
    }

    #[test]
    fn finds_the_trashed_among_given_assets() {
        let (_directory, store) = store();
        let mut assets: Vec<TimelineAsset> = ["older", "newer", "kept"]
            .iter()
            .zip(["2026-01-01T10:00:00Z", "2026-01-02T10:00:00Z", "2026-01-03T10:00:00Z"])
            .map(|(id, taken)| asset(id, taken))
            .collect();
        assets[0].is_trashed = true;
        assets[1].is_trashed = true;
        store.apply(&Snapshot { assets, ..Snapshot::default() }, 0).expect("apply");
        let named = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect::<Vec<_>>();
        let id = |key: i64| store.asset_id(key).expect("id").expect("known");

        let rows = store.trashed_among(&named(&["older", "kept", "missing", "newer"])).expect("rows");
        assert_eq!(
            rows.iter().map(|row| id(row.key)).collect::<Vec<_>>(),
            ["newer", "older"],
            "as the trash shows them"
        );
        assert_eq!(rows[0].flags & flags::TRASHED, flags::TRASHED);
        let keys = store.trashed_keys(&named(&["older", "kept", "missing", "newer"])).expect("keys");
        assert_eq!(keys.into_iter().map(id).collect::<Vec<_>>(), ["older", "newer"], "in the order asked for");
        assert_eq!(store.trashed_among(&[]).expect("none"), Vec::new());
        assert_eq!(store.trashed_keys(&named(&["it's \"quoted\""])).expect("none"), Vec::<i64>::new());
        assert_eq!(store.timeline(&Scope::Notice("n".to_owned()), LibraryFilter::All, 0).expect("none"), Vec::new());
    }

    #[test]
    fn recently_added_covers_thirty_days_by_upload_time() {
        let (_directory, store) = store();
        let now = Timestamp::from_str("2026-03-01T00:00:00Z").expect("now");
        let mut fresh = asset("fresh", "2020-01-01T00:00:00Z");
        fresh.uploaded_at = Timestamp::from_str("2026-02-20T00:00:00Z").expect("t");
        let mut stale = asset("stale", "2026-02-25T00:00:00Z");
        stale.uploaded_at = Timestamp::from_str("2026-01-01T00:00:00Z").expect("t");
        store.apply(&Snapshot { assets: vec![fresh, stale], ..Snapshot::default() }, 0).expect("apply");
        let rows = store
            .timeline(&Scope::Collection(PhotoCollection::RecentlyAdded), LibraryFilter::All, now.as_second())
            .expect("recent");
        assert_eq!(rows.len(), 1);
        assert_eq!(store.asset_id(rows[0].key).expect("id").as_deref(), Some("fresh"));
    }

    #[test]
    fn members_survive_refreshes_until_their_album_changes_or_goes() {
        let (_directory, store) = store();
        let album = |updated: &str| Album {
            id: "album".to_owned(),
            name: "Trip".to_owned(),
            description: String::new(),
            cover_asset_id: None,
            asset_count: 1,
            start: None,
            end: None,
            updated_at: Timestamp::from_str(updated).expect("t"),
            shared: false,
            owner_id: None,
        };
        let assets = vec![asset("a", "2026-01-01T10:00:00Z"), asset("b", "2026-01-02T10:00:00Z")];
        store
            .apply(
                &Snapshot {
                    assets: assets.clone(),
                    albums: vec![album("2026-01-01T00:00:00Z")],
                    ..Snapshot::default()
                },
                0,
            )
            .expect("apply");
        store.set_members(Collection::Album("album"), &["a".to_owned()], 1).expect("members");
        let scope = Scope::Album("album".to_owned());
        assert_eq!(store.timeline(&scope, LibraryFilter::All, 0).expect("album").len(), 1);

        store
            .apply(
                &Snapshot {
                    assets: assets.clone(),
                    albums: vec![album("2026-01-01T00:00:00Z")],
                    ..Snapshot::default()
                },
                0,
            )
            .expect("unchanged album");
        assert_eq!(store.timeline(&scope, LibraryFilter::All, 0).expect("album").len(), 1);

        store.apply(&Snapshot { assets, ..Snapshot::default() }, 0).expect("album deleted");
        assert_eq!(store.timeline(&scope, LibraryFilter::All, 0).expect("album").len(), 0);
    }

    #[test]
    fn replaces_memories_and_clears_everything() {
        let (_directory, store) = store();
        let memory = Memory {
            id: "m".to_owned(),
            kind: MemoryKind::OnThisDay,
            memory_at: Timestamp::from_str("2026-01-01T00:00:00Z").expect("t"),
            year: 2020,
            person_name: None,
            asset_ids: vec!["a".to_owned(), "b".to_owned()],
        };
        let snapshot = Snapshot { memories: vec![memory.clone()], ..Snapshot::default() };
        store.apply(&snapshot, 0).expect("apply");
        store.apply(&snapshot, 0).expect("apply twice");
        store.clear().expect("clear");
        assert_eq!(store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline").len(), 0);
    }

    #[test]
    fn another_account_gets_none_of_the_keys_the_app_may_still_hold() {
        let (_directory, store) = store();
        let of = |ids: &[&str]| Snapshot {
            assets: ids.iter().map(|id| asset(id, "2026-01-01T10:00:00Z")).collect(),
            ..Snapshot::default()
        };
        let mut given = HashSet::new();
        // Signed in to, out of without a sync, and in again.
        for assets in [&["a", "b"][..], &[], &["c", "d", "e"], &["a"]] {
            store.apply(&of(assets), store.begin_refresh()).expect("apply");
            let rows = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
            assert_eq!(rows.len(), assets.len());
            assert!(rows.iter().all(|row| given.insert(row.key)), "{rows:?}");
            store.clear().expect("clear");
        }
    }

    fn album(id: &str, name: &str, cover: Option<&str>, end: Option<&str>) -> Album {
        Album {
            id: id.to_owned(),
            name: name.to_owned(),
            description: String::new(),
            cover_asset_id: cover.map(str::to_owned),
            asset_count: 7,
            start: None,
            end: end.map(|end| Timestamp::from_str(end).expect("t")),
            updated_at: Timestamp::from_str("2026-01-01T00:00:00Z").expect("t"),
            shared: false,
            owner_id: None,
        }
    }

    fn person(id: &str, name: &str, is_hidden: bool, is_favorite: bool) -> Person {
        Person { id: id.to_owned(), name: name.to_owned(), is_hidden, is_favorite, birth_date: None }
    }

    #[test]
    fn lists_albums_people_and_places() {
        let (_directory, store) = store();
        let mut archived = asset("archived", "2026-03-01T10:00:00Z");
        archived.visibility = Visibility::Archive;
        let mut elsewhere = asset("elsewhere", "2026-02-01T10:00:00Z");
        elsewhere.city = Some("Stuttgart".to_owned());
        elsewhere.location = None;
        let mut nowhere = asset("nowhere", "2026-02-02T10:00:00Z");
        nowhere.city = None;
        let mut new = asset("new", "2026-01-05T10:00:00Z");
        new.location = Some(Location { latitude: 48.74, longitude: 9.31 });
        let snapshot = Snapshot {
            assets: vec![asset("old", "2026-01-01T10:00:00Z"), new, archived, elsewhere, nowhere],
            albums: vec![
                album("undated", "Undated", None, None),
                album("older", "Older", Some("old"), Some("2025-06-01T00:00:00Z")),
                album("newer", "Newer", Some("missing"), Some("2026-06-01T00:00:00Z")),
            ],
            people: vec![
                person("unnamed", "", false, false),
                person("bea", "Bea", false, false),
                person("hidden", "Hidden", true, false),
                person("anna", "Anna", false, true),
                person("carl", "Carl", false, false),
            ],
            memories: Vec::new(),
        };
        store.apply(&snapshot, 0).expect("apply");

        let albums = store.albums().expect("albums");
        let names: Vec<&str> = albums.iter().map(|album| album.name.as_str()).collect();
        assert_eq!(names, ["Newer", "Older", "Undated"]);
        assert_eq!(albums[0].cover, None, "the cover is not in the library");
        assert_eq!(
            albums[1].cover,
            store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline").last().map(|row| row.key)
        );
        assert_eq!(albums[1].count, 7);

        let people: Vec<String> =
            store.people(LibraryFilter::All).expect("people").into_iter().map(|person| person.id).collect();
        assert_eq!(people, ["anna", "bea", "carl", "unnamed"]);

        let places = store.places(LibraryFilter::All).expect("places");
        assert_eq!(places.len(), 2);
        assert_eq!((places[0].city.as_str(), places[0].count), ("Esslingen", 2));
        assert_eq!(places[0].country.as_deref(), Some("Germany"));
        assert_eq!(store.asset_id(places[0].cover).expect("id").as_deref(), Some("new"));
        assert_eq!(
            places[0].location,
            Some(Location { latitude: 48.74, longitude: 9.31 }),
            "where the cover was taken"
        );
        assert_eq!((places[1].city.as_str(), places[1].count), ("Stuttgart", 1));
        assert_eq!(places[1].location, None);
    }

    #[test]
    fn lists_memories_with_the_assets_in_the_library() {
        let (_directory, store) = store();
        let memory = |id: &str, at: &str, year: i32, assets: &[&str]| Memory {
            id: id.to_owned(),
            kind: MemoryKind::OnThisDay,
            memory_at: Timestamp::from_str(at).expect("t"),
            year,
            person_name: None,
            asset_ids: assets.iter().map(|&id| id.to_owned()).collect(),
        };
        let mut trashed = asset("trashed", "2020-01-03T10:00:00Z");
        trashed.is_trashed = true;
        let snapshot = Snapshot {
            assets: vec![asset("a", "2020-01-01T10:00:00Z"), asset("b", "2020-01-02T10:00:00Z"), trashed],
            memories: vec![
                memory("older", "2026-01-01T00:00:00Z", 2020, &["a"]),
                memory("newer", "2026-01-02T00:00:00Z", 2020, &["trashed", "missing", "a", "b"]),
                memory("gone", "2026-01-03T00:00:00Z", 2019, &["missing"]),
                memory("upcoming", "2026-02-01T00:00:00Z", 2020, &["a"]),
            ],
            ..Snapshot::default()
        };
        store.apply(&snapshot, 0).expect("apply");

        let now = Timestamp::from_str("2026-01-10T00:00:00Z").expect("t").as_second();
        let memories = store.memories(now).expect("memories");
        let ids: Vec<&str> = memories.iter().map(|memory| memory.id.as_str()).collect();
        assert_eq!(ids, ["newer", "older"]);
        assert_eq!(memories[0].count, 2);
        assert_eq!(memories[0].shown_at, Timestamp::from_str("2026-01-02T00:00:00Z").expect("t").as_second());
        assert_eq!(memories[0].kind, crate::model::MemoryKind::OnThisDay);
        let rows = store.timeline(&Scope::Memory("newer".to_owned()), LibraryFilter::All, 0).expect("memory");
        let order: Vec<Option<String>> = rows.iter().map(|row| store.asset_id(row.key).expect("id")).collect();
        assert_eq!(order, [Some("a".to_owned()), Some("b".to_owned())], "in the memory's order");
        assert_eq!(memories[0].cover, Some(rows[0].key));
    }

    #[test]
    fn knows_the_video_of_a_live_photo() {
        let (_directory, store) = store();
        let mut live = asset("live", "2020-01-02T10:00:00Z");
        live.live_video_id = Some("motion".to_owned());
        store
            .apply(&Snapshot { assets: vec![asset("still", "2020-01-01T10:00:00Z"), live], ..Snapshot::default() }, 0)
            .expect("apply");
        let rows = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
        assert_eq!(store.live_video_id(rows[0].key).expect("live").as_deref(), Some("motion"));
        assert_eq!(rows[0].flags & flags::LIVE_PHOTO, flags::LIVE_PHOTO);
        assert_eq!(store.live_video_id(rows[1].key).expect("still"), None);
        assert_eq!(store.live_video_id(-1).expect("unknown"), None);
    }

    #[test]
    fn search_results_keep_the_server_order_and_only_the_last_queries() {
        let (_directory, store) = store();
        let mut trashed = asset("trashed", "2020-01-03T10:00:00Z");
        trashed.is_trashed = true;
        let mut hidden = asset("hidden", "2020-01-04T10:00:00Z");
        hidden.visibility = Visibility::Hidden;
        let mut archived = asset("archived", "2020-01-05T10:00:00Z");
        archived.visibility = Visibility::Archive;
        let assets =
            vec![asset("a", "2020-01-01T10:00:00Z"), asset("b", "2020-01-02T10:00:00Z"), trashed, hidden, archived];
        store.apply(&Snapshot { assets, ..Snapshot::default() }, 0).expect("apply");
        let ids = |scope: Scope| -> Vec<String> {
            let rows = store.timeline(&scope, LibraryFilter::All, 0).expect("timeline");
            rows.iter().map(|row| store.asset_id(row.key).expect("id").expect("known")).collect()
        };
        let found = |ids: &[&str]| -> Vec<String> { ids.iter().map(|&id| id.to_owned()).collect() };

        store
            .set_search_results("beach", &found(&["b", "trashed", "missing", "hidden", "archived", "a"]), 1)
            .expect("save");
        assert_eq!(ids(Scope::Search("beach".to_owned())), ["b", "archived", "a"]);
        assert_eq!(ids(Scope::Search("Beach".to_owned())), Vec::<String>::new());

        store.set_search_results("beach", &found(&["a"]), 2).expect("search again");
        assert_eq!(ids(Scope::Search("beach".to_owned())), ["a"]);

        for later in 0..KEPT_SEARCHES {
            store.set_search_results(&format!("query {later}"), &found(&["b"]), 3 + i64::from(later)).expect("save");
        }
        assert_eq!(ids(Scope::Search("beach".to_owned())), Vec::<String>::new(), "the oldest query is dropped");
        assert_eq!(ids(Scope::Search("query 0".to_owned())), ["b"]);

        store.clear().expect("clear");
        assert_eq!(ids(Scope::Search("query 0".to_owned())), Vec::<String>::new());
    }

    #[test]
    fn migrates_a_store_of_every_earlier_version() {
        for earlier in 1..MIGRATIONS.len() {
            let directory = tempfile::tempdir().expect("temp dir");
            let path = directory.path().join("library.sqlite3");
            {
                let connection = Connection::open(&path).expect("open");
                for migration in &MIGRATIONS[..earlier] {
                    connection.execute_batch(migration).expect("earlier version");
                }
                let version = i64::try_from(earlier).expect("small");
                connection.pragma_update(None, "user_version", version).expect("version");
                connection
                    .execute("INSERT INTO people (id, name, is_hidden, is_favorite) VALUES ('p', 'Pat', 0, 0)", [])
                    .expect("person");
            }
            let store = Store::open(&path).expect("migrate");
            assert_eq!(store.people(LibraryFilter::All).expect("people").len(), 1, "from version {earlier}");
            assert_eq!(store.pending_changes().expect("queue"), 0);
            let version: i64 =
                lock(&store.reader).query_row("PRAGMA user_version", [], |row| row.get(0)).expect("version");
            assert_eq!(version, i64::try_from(MIGRATIONS.len()).expect("small"));
        }
    }

    #[test]
    fn syncs_from_the_start_again_after_learning_more_of_the_assets() {
        for version in [5_u8, 8, 9, 10, 11, 12, 13, 14, 15, 16, 21, 22] {
            let directory = tempfile::tempdir().expect("temp dir");
            let path = directory.path().join("library.sqlite3");
            {
                let connection = Connection::open(&path).expect("open");
                for migration in &MIGRATIONS[..usize::from(version)] {
                    connection.execute_batch(migration).expect("earlier version");
                }
                connection.pragma_update(None, "user_version", version).expect("version");
                connection.execute("UPDATE sync_state SET cursor = '42', resyncing = 0", []).expect("cursor");
                connection.execute("INSERT INTO resync_seen (kind, id) VALUES ('asset', 'a')", []).expect("seen");
            }
            let store = Store::open(&path).expect("migrate");
            assert_eq!(store.sync_state().expect("state"), SyncState { cursor: None, resyncing: true });
            let seen: i64 =
                lock(&store.reader).query_row("SELECT count(*) FROM resync_seen", [], |row| row.get(0)).expect("seen");
            assert_eq!(seen, 0, "from version {version}");
        }
    }

    #[test]
    fn what_an_earlier_version_left_in_the_queue_was_edited_just_now() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        let turned = Settings::turned_by(None, 1);
        let change = |request: Value| {
            let photos = ["a", "b"].map(|id| json!({ "id": id, "edit": turned }));
            json!({ "kind": "edit", "request": request, "photos": photos }).to_string()
        };
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..20] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 20).expect("version");
            connection.execute("UPDATE sync_state SET cursor = '42', resyncing = 0", []).expect("cursor");
            for request in
                [json!({ "edit": "turn", "quarters": 1 }), json!({ "edit": "undo", "command": Uuid::now_v7() })]
            {
                connection
                    .execute("INSERT INTO changes (change, undo) VALUES (?1, '{\"removed\":[]}')", [change(request)])
                    .expect("queue");
            }
            connection
                .execute("INSERT INTO changes (change, undo) VALUES ('{\"kind\":\"trash\",\"ids\":[\"a\"]}', '{}')", [])
                .expect("queue");
        }
        let store = Store::open(&path).expect("migrate");
        let connection = lock(&store.reader);
        let queued = connection
            .prepare("SELECT change FROM changes ORDER BY id")
            .and_then(|mut rows| rows.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<Change>>>())
            .expect("the queue");
        let [Change::Edit(turn), Change::Edit(undo), Change::Trash { .. }] = &queued[..] else { panic!("{queued:?}") };
        let now = Timestamp::now().as_second();
        for photo in &turn.photos {
            assert!(photo.own_edit_at.is_some_and(|made| (now - 60..=now).contains(&made)), "{photo:?}");
            assert_eq!(photo.edit, turned);
        }
        assert_eq!(turn.photos.len(), 2);
        assert!(
            undo.photos.iter().all(|photo| photo.own_edit_at.is_none()),
            "nobody knows from when what it brings back is"
        );
    }

    /// A store at version 21, whose assets are told but for what they show, with a change that waits for the server.
    #[test]
    fn learns_what_photos_show_and_keeps_the_queue_of_the_store_before() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        let id = "0197a3a0-0000-7000-8000-00000000000a";
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..21] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 21).expect("version");
            connection
                .execute_batch(&format!(
                    r#"
                    INSERT INTO libraries (id, kind, name) VALUES ('p', 'personal', NULL);
                    INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed, library_id, server_library_id, traits)
                    VALUES ('{id}', 'me', 1, 0, 0, 1, 0, 0, 1, 'timeline', 0, 'p', 'p', 2),
                        ('other', 'me', 2, 0, 0, 1, 0, 0, 0, 'timeline', 0, 'p', 'p', 0);
                    INSERT INTO changes (change, undo, command_id) VALUES
                        ('{{"kind":"favorite","ids":["{id}"],"favorite":true}}', '{{"removed":[]}}',
                            '0197a3a0-0000-7000-8000-000000000001'),
                        ('{{"kind":"delete","ids":["gone"]}}', '{{"removed":[{{"key":9,"id":"gone","owner_id":"me",
                            "taken_at":3,"utc_offset":0,"uploaded_at":0,"ratio":1.0,"thumbhash":null,"color":0,
                            "is_video":false,"duration_ms":null,"is_favorite":false,"visibility":"timeline",
                            "is_trashed":false,"live_video_id":null,"city":null,"country":null,"latitude":null,
                            "longitude":null,"library_id":"p","server_library_id":"p","traits":2}}]}}', NULL);
                    UPDATE sync_state SET cursor = '42', resyncing = 0, tells_collections = 1;
                    "#
                ))
                .expect("data");
        }
        let store = Store::open(&path).expect("migrate");
        let selfies = Scope::Collection(PhotoCollection::Selfies);
        assert_eq!(ids(&store, &selfies), [id], "nothing goes until it is read again");
        assert_eq!(ids(&store, &Scope::Favorites), [id]);
        assert_eq!(store.sync_state().expect("state"), SyncState { cursor: None, resyncing: true });
        let collections = store.collections(LibraryFilter::All, 0).expect("collections");
        assert_eq!((collections.is_told, collections.is_complete), (Some(true), false));
        let key = store.keys_of(&[id.to_owned()]).expect("keys")[0];
        assert_eq!(store.contents(key).expect("contents"), None);

        // The server that is asked for everything again tells it by now.
        let library = "0197a3a0-0000-7000-8000-00000000000b";
        let page = json!({
            "users": [], "stacks": [], "albums": [], "albumAssets": [], "tombstones": [], "cursor": "43",
            "hasMore": false, "trashDays": 30,
            "libraries": [{ "id": library, "kind": "personal", "name": null, "members": [] }],
            "assets": [{
                "id": id, "libraryId": library, "contributorId": library, "kind": "image", "capture": null,
                "place": null, "width": 4, "height": 3, "durationMs": null, "livePhoto": false, "cameraPhoto": true,
                "favourite": false, "archived": false, "caption": null, "trashedAt": null, "trashedBy": null,
                "display": "processed", "primaryResourceId": id, "stackId": null, "thumbhash": null,
                "createdAt": "2026-12-20T10:00:00Z", "resources": [], "takenByContributor": true,
                "traits": { "selfie": true, "document": false, "receipt": true, "qrCode": true },
            }],
        });
        let page = SyncedPage::read(page.to_string().as_bytes()).expect("a page");
        store.apply_page(&page, store.begin_refresh()).expect("apply");
        assert_eq!(store.contents(key).expect("contents"), Some(vec![PhotoContent::Receipt]));
        assert_eq!(ids(&store, &Scope::Collection(PhotoCollection::QrCodes)), [id]);
        assert_eq!(ids(&store, &Scope::Library), [id], "the other one is gone on the server");
        assert!(store.collections(LibraryFilter::All, 0).expect("collections").is_complete);

        assert_eq!(ids(&store, &Scope::Favorites), [id], "the change still waits on top");
        let (favourite, change) = store.next_change().expect("next").expect("queued");
        assert_eq!(change, Change::Favorite { ids: vec![id.to_owned()], favorite: true });
        let command = store.command_id(favourite).expect("command").to_string();
        assert_eq!(command, "0197a3a0-0000-7000-8000-000000000001", "under the id the server may know it by");
        store.reject(favourite).expect("reject");
        assert_eq!(ids(&store, &Scope::Favorites), Vec::<String>::new());
        assert_eq!(store.pending_changes().expect("pending"), 1);
    }

    #[test]
    fn learns_which_library_the_server_has_the_assets_of_an_earlier_store_in() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..6] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 6).expect("version");
            connection
                .execute_batch(
                    r#"
                    INSERT INTO libraries (id, kind, name) VALUES ('p', 'personal', NULL), ('s', 'shared', 'Family');
                    INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed, library_id)
                    VALUES ('mine', 'me', 3, 0, 0, 1, 0, 0, 0, 'timeline', 0, 'p'),
                        ('ours', 'me', 2, 0, 0, 1, 0, 0, 0, 'timeline', 0, 's'),
                        ('immich', 'me', 1, 0, 0, 1, 0, 0, 0, 'timeline', 0, NULL);
                    INSERT INTO changes (change, undo) VALUES ('{"kind":"delete","ids":["gone"]}',
                        '{"changed":[],"removed":[{"key":9,"id":"gone","owner_id":"me","taken_at":0,"utc_offset":0,
                        "uploaded_at":0,"ratio":1.0,"thumbhash":null,"color":0,"is_video":false,"duration_ms":null,
                        "is_favorite":false,"visibility":"timeline","is_trashed":false,"live_video_id":null,
                        "city":null,"country":null,"latitude":null,"longitude":null,"library_id":"s"}]}');
                    "#,
                )
                .expect("data");
        }
        let store = Store::open(&path).expect("migrate");
        let key = |id: &str| -> i64 {
            let sql = "SELECT key FROM assets WHERE id = ?1";
            lock(&store.reader).query_row(sql, [id], |row| row.get(0)).expect("the asset")
        };
        assert_eq!(ids(&store, &Scope::Library), ["mine", "ours", "immich"]);
        store.enqueue_move(&[key("mine")], true, "me", 10).expect("move");
        store.enqueue_move(&[key("ours")], false, "me", 10).expect("move back");
        let shown = |filter| -> Vec<i64> {
            store.timeline(&Scope::Library, filter, 0).expect("timeline").iter().map(|row| row.key).collect()
        };
        assert_eq!(shown(LibraryFilter::Shared), [key("mine")]);

        // The deletion an earlier version queued comes back with the library it had.
        for _ in 0..3 {
            store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        }
        assert_eq!(shown(LibraryFilter::Personal), [key("mine")]);
        assert_eq!(shown(LibraryFilter::Shared), [key("ours"), key("gone")]);
        store.enqueue_move(&[key("gone")], false, "me", 10).expect("move");
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(shown(LibraryFilter::Shared), [key("ours"), key("gone")]);
    }

    #[test]
    fn keeps_the_stacks_and_the_queue_of_a_store_that_showed_every_asset() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..9] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 9).expect("version");
            connection
                .execute_batch(
                    r#"
                    INSERT INTO libraries (id, kind, name) VALUES ('p', 'personal', NULL);
                    INSERT INTO stacks (id, library_id, kind, key_asset_id) VALUES ('burst', 'p', 'burst', 'second');
                    INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed, library_id, server_library_id, stack_id)
                    VALUES ('first', 'me', 1, 0, 0, 1, 0, 0, 1, 'timeline', 0, 'p', 'p', 'burst'),
                        ('second', 'me', 2, 0, 0, 1, 0, 0, 0, 'timeline', 0, 'p', 'p', 'burst');
                    INSERT INTO changes (change, undo, command_id) VALUES
                        ('{"kind":"favorite","ids":["first"],"favorite":true}', '{"changed":["first"],"removed":[]}',
                            '0197a3a0-0000-7000-8000-000000000001'),
                        ('{"kind":"delete","ids":["third"]}', '{"changed":[],"removed":[{"key":9,"id":"third",
                            "owner_id":"me","taken_at":3,"utc_offset":0,"uploaded_at":0,"ratio":1.0,"thumbhash":null,
                            "color":0,"is_video":false,"duration_ms":null,"is_favorite":false,"visibility":"timeline",
                            "is_trashed":false,"live_video_id":null,"city":null,"country":null,"latitude":null,
                            "longitude":null,"library_id":"p","server_library_id":"p","stack_id":"burst",
                            "is_dated":true}]}', NULL);
                    "#,
                )
                .expect("data");
        }
        let store = Store::open(&path).expect("migrate");
        assert_eq!(ids(&store, &Scope::Library), ["second"]);
        let (favourite, change) = store.next_change().expect("next").expect("queued");
        assert_eq!(change, Change::Favorite { ids: vec!["first".to_owned()], favorite: true });
        assert_eq!(
            store.command_id(favourite).expect("command").to_string(),
            "0197a3a0-0000-7000-8000-000000000001",
            "sent under the id it may have reached the server with"
        );
        store.complete(favourite).expect("complete");
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(timeline(&store, &Scope::Library)[0].stack, 3, "the deleted photo is back in its stack");

        // A refused key photo goes back to the one the earlier version knew.
        store.enqueue(&[Change::KeyPhoto { id: "first".to_owned() }]).expect("key photo");
        assert_eq!(ids(&store, &Scope::Library), ["first"]);
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(ids(&store, &Scope::Library), ["second"]);
    }

    #[test]
    fn learns_what_the_server_had_before_the_queue_of_an_earlier_store() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..10] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 10).expect("version");
            connection
                .execute_batch(
                    r#"
                    INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed)
                    VALUES ('sent', 'me', 4, 0, 0, 1, 0, 0, 1, 'timeline', 0),
                        ('both', 'me', 3, 0, 0, 1, 0, 0, 0, 'archive', 0),
                        ('had', 'me', 2, 0, 0, 1, 0, 0, 1, 'timeline', 0),
                        ('back', 'me', 1, 0, 0, 1, 0, 0, 0, 'timeline', 0);
                    INSERT INTO changes (change, undo, sent_epoch) VALUES
                        ('{"kind":"favorite","ids":["sent"],"favorite":true}', '{"changed":["sent"],"removed":[]}', 3),
                        ('{"kind":"favorite","ids":["both","had"],"favorite":true}',
                            '{"changed":["both"],"removed":[]}', NULL),
                        ('{"kind":"favorite","ids":["both"],"favorite":false}',
                            '{"changed":["both"],"removed":[]}', NULL),
                        ('{"kind":"archive","ids":["both"],"archived":true}',
                            '{"changed":["both"],"removed":[]}', NULL),
                        ('{"kind":"restore","ids":["back"]}', '{"changed":["back"],"removed":[]}', NULL),
                        ('{"kind":"trash","ids":["back"]}', '{"changed":["back"],"removed":[]}', NULL),
                        ('{"kind":"restore","ids":["back"]}', '{"changed":["back"],"removed":[]}', NULL);
                    "#,
                )
                .expect("data");
        }
        let store = Store::open(&path).expect("migrate");
        assert_eq!((store.pending_changes().expect("pending"), all_changes(&store)), (6, 7));
        assert_eq!(ids(&store, &Scope::Favorites), ["sent", "had"]);
        assert_eq!(ids(&store, &Scope::Archive), ["both"]);
        assert_eq!(ids(&store, &Scope::Library), ["sent", "had", "back"]);

        while let Some((id, _)) = store.next_change().expect("next") {
            store.reject(id).expect("reject");
        }
        assert_eq!(ids(&store, &Scope::Favorites), ["sent", "had"], "the server had these");
        assert_eq!(ids(&store, &Scope::Archive), Vec::<String>::new());
        assert_eq!(ids(&store, &Scope::Library), ["sent", "both", "had"]);
        assert_eq!(ids(&store, &Scope::Trash), ["back"]);
    }

    #[test]
    fn turns_a_photo_of_an_earlier_store_and_back_before_it_is_synced_again() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..14] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 14).expect("version");
            connection
                .execute_batch(
                    "INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed)
                     VALUES ('wide', 'me', 1, 0, 0, 2, 0, 0, 0, 'timeline', 0)",
                )
                .expect("data");
        }
        let store = Store::open(&path).expect("migrate");
        let before = timeline(&store, &Scope::Library);
        let turned = |edit: Option<&Settings>| (Settings::turned_by(edit, 1), EditRequest::Turn { quarters: 1 });
        store.enqueue_edits(&[before[0].key], 10, turned).expect("turn");
        assert_eq!(timeline(&store, &Scope::Library)[0].ratio.to_bits(), 0.5_f32.to_bits());
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(timeline(&store, &Scope::Library), before);
    }

    /// Everything a change can touch, to compare before and after.
    fn state(store: &Store) -> Vec<Vec<AssetRow>> {
        [Scope::Library, Scope::Favorites, Scope::Archive, Scope::Trash, Scope::Album("album".to_owned())]
            .iter()
            .map(|scope| store.timeline(scope, LibraryFilter::All, 0).expect("timeline"))
            .collect()
    }

    fn timeline(store: &Store, scope: &Scope) -> Vec<AssetRow> {
        store.timeline(scope, LibraryFilter::All, 0).expect("timeline")
    }

    fn ids(store: &Store, scope: &Scope) -> Vec<String> {
        timeline(store, scope).iter().map(|row| store.asset_id(row.key).expect("id").expect("known")).collect()
    }

    fn owned(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|&id| id.to_owned()).collect()
    }

    /// Three assets, b a favourite, c archived, and an album holding a.
    fn library() -> (tempfile::TempDir, Store, Snapshot) {
        let (directory, store) = store();
        let mut favorite = asset("b", "2026-01-02T10:00:00Z");
        favorite.is_favorite = true;
        let mut archived = asset("c", "2026-01-03T10:00:00Z");
        archived.visibility = Visibility::Archive;
        let snapshot = Snapshot {
            assets: vec![asset("a", "2026-01-01T10:00:00Z"), favorite, archived],
            albums: vec![album("album", "Trip", None, None)],
            ..Snapshot::default()
        };
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        store.set_members(Collection::Album("album"), &owned(&["a"]), 1).expect("members");
        (directory, store, snapshot)
    }

    fn all_changes(store: &Store) -> u32 {
        lock(&store.reader).query_row("SELECT COUNT(*) FROM changes", [], |row| row.get(0)).expect("count")
    }

    #[test]
    fn changes_apply_at_once_and_a_rejected_one_undoes_exactly_what_it_did() {
        let (_directory, store, _) = library();
        let cases = [
            (Change::Favorite { ids: owned(&["a", "b", "missing"]), favorite: true }, Scope::Favorites, vec!["b", "a"]),
            (Change::Favorite { ids: owned(&["b"]), favorite: false }, Scope::Favorites, vec![]),
            (Change::Archive { ids: owned(&["a", "c"]), archived: true }, Scope::Archive, vec!["c", "a"]),
            (Change::Archive { ids: owned(&["a", "c"]), archived: false }, Scope::Archive, vec![]),
            (Change::Trash { ids: owned(&["a"]) }, Scope::Trash, vec!["a"]),
            (Change::Delete { ids: owned(&["a", "b"]) }, Scope::Library, vec![]),
            (
                Change::AddToAlbum { album: "album".to_owned(), ids: owned(&["a", "b"]) },
                Scope::Album("album".to_owned()),
                vec!["b", "a"],
            ),
            (
                Change::RemoveFromAlbum { album: "album".to_owned(), ids: owned(&["a"]) },
                Scope::Album("album".to_owned()),
                vec![],
            ),
        ];
        for (change, scope, expected) in cases {
            let before = state(&store);
            store.enqueue(std::slice::from_ref(&change)).expect("enqueue");
            assert_eq!(ids(&store, &scope), owned(&expected), "{change:?}");
            assert_eq!(store.pending_changes().expect("pending"), 1);
            let (id, next) = store.next_change().expect("next").expect("queued");
            assert_eq!(next, change);
            store.reject(id).expect("reject");
            assert_eq!(state(&store), before, "{change:?} is undone");
            assert_eq!(store.pending_changes().expect("pending"), 0);
        }
    }

    /// A store with four assets, the first in the trash and the second in the album `album`, their ids and the snapshot.
    fn numbered() -> (tempfile::TempDir, Store, [String; 4], Snapshot) {
        let ids = [1, 2, 3, 4].map(|number| Uuid::from_u128(number).to_string());
        let mut assets = ids.clone().map(|id| asset(&id, "2026-01-01T10:00:00Z"));
        assets[0].is_trashed = true;
        let snapshot = Snapshot {
            assets: assets.to_vec(),
            albums: vec![album("album", "Trip", None, None)],
            ..Snapshot::default()
        };
        let (directory, store) = store();
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        store.set_members(Collection::Album("album"), &ids[1..2], 1).expect("members");
        (directory, store, ids, snapshot)
    }

    #[test]
    fn what_is_left_out_of_a_change_shows_as_on_the_server_and_the_others_keep_it() {
        type Make<'a> = dyn Fn(Vec<String>) -> Change + 'a;
        let album = "album".to_owned();
        let cases: [(&Make<'_>, Scope, Vec<usize>); 5] = [
            (&|ids| Change::Favorite { ids, favorite: true }, Scope::Favorites, vec![2]),
            (&|ids| Change::Archive { ids, archived: true }, Scope::Archive, vec![2]),
            (&|ids| Change::AddToAlbum { album: album.clone(), ids }, Scope::Album(album.clone()), vec![1, 2]),
            (&|ids| Change::RemoveFromAlbum { album: album.clone(), ids }, Scope::Album(album.clone()), vec![1]),
            (&|ids| Change::Trash { ids }, Scope::Trash, vec![0, 1, 2]),
        ];
        for (make, scope, expected) in cases {
            let (_directory, store, all, _) = numbered();
            store.enqueue(&[make(all[1..3].to_vec())]).expect("enqueue");
            let (id, change) = store.next_change().expect("next").expect("queued");
            let command = store.command_id(id).expect("command");
            let (gone, other) = (Uuid::from_u128(2), Uuid::from_u128(3));
            assert!(!store.leave_out(id, &[]).expect("none"), "{change:?}");
            assert!(!store.leave_out(id, &[Uuid::from_u128(4)]).expect("not in it"), "{change:?}");
            assert!(!store.leave_out(id, &[gone, other]).expect("all"), "{change:?}");
            assert_eq!(store.next_change().expect("next"), Some((id, change.clone())));

            assert!(store.leave_out(id, &[gone]).expect("one"), "{change:?}");

            assert_eq!(store.next_change().expect("next"), Some((id, make(vec![all[2].clone()]))));
            assert_eq!(store.command_id(id).expect("command"), command);
            let mut shown = ids(&store, &scope);
            shown.sort();
            assert_eq!(shown, expected.iter().map(|&index| all[index].clone()).collect::<Vec<_>>(), "{change:?}");
        }
    }

    #[test]
    fn a_restored_asset_that_is_gone_goes_back_to_the_trash_until_a_refresh_takes_it() {
        let (_directory, store, all, mut snapshot) = numbered();
        snapshot.assets[1].is_trashed = true;
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        store.enqueue(&[Change::Restore { ids: all[..2].to_vec() }]).expect("enqueue");
        let (id, _) = store.next_change().expect("next").expect("queued");
        assert!(store.leave_out(id, &[Uuid::from_u128(1)]).expect("one"));
        assert_eq!(ids(&store, &Scope::Trash), all[..1]);
    }

    #[test]
    fn a_deletion_refused_after_one_was_left_out_does_not_bring_that_one_back() {
        let (_directory, store, all, _) = numbered();
        store.enqueue(&[Change::Delete { ids: all[1..].to_vec() }]).expect("enqueue");
        let (id, _) = store.next_change().expect("next").expect("queued");
        assert!(store.leave_out(id, &[Uuid::from_u128(2)]).expect("one"));
        assert_eq!(ids(&store, &Scope::Library), Vec::<String>::new(), "it stays away");
        assert_eq!(store.next_change().expect("next"), Some((id, Change::Delete { ids: all[2..].to_vec() })));
        store.reject(id).expect("reject");
        let mut back = ids(&store, &Scope::Library);
        back.sort();
        assert_eq!(back, all[2..]);
    }

    #[test]
    fn a_change_is_empty_only_without_all_its_assets() {
        let [first, second] = [1, 2].map(Uuid::from_u128);
        let ids = vec![first.to_string(), second.to_string()];
        let both = [first, second];
        assert!(Change::Delete { ids: ids.clone() }.is_empty_without(&both));
        assert!(Change::Favorite { ids: ids.clone(), favorite: false }.is_empty_without(&both));
        assert!(!Change::Favorite { ids, favorite: false }.is_empty_without(&both[..1]), "the other is there");
        assert!(!Change::KeyPhoto { id: first.to_string() }.is_empty_without(&both), "it is about that one");
        assert!(!Change::Trash { ids: Vec::new() }.is_empty_without(&both), "it named none");
    }

    #[test]
    fn restoring_and_its_undo_move_assets_out_of_the_trash_and_back() {
        let (_directory, store, mut snapshot) = library();
        snapshot.assets[0].is_trashed = true;
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        let before = state(&store);
        store.enqueue(&[Change::Restore { ids: owned(&["a"]) }]).expect("enqueue");
        assert_eq!(ids(&store, &Scope::Trash), Vec::<String>::new());
        assert_eq!(ids(&store, &Scope::Library), ["b", "a"]);
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(state(&store), before);
    }

    #[test]
    fn an_undone_deletion_keeps_the_local_key() {
        let (_directory, store, _) = library();
        let key = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline")[1].key;
        store.enqueue(&[Change::Delete { ids: owned(&["a"]) }]).expect("enqueue");
        assert_eq!(store.asset_id(key).expect("id"), None);
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(store.asset_id(key).expect("id").as_deref(), Some("a"));
    }

    #[test]
    fn a_refused_deletion_leaves_out_what_the_server_deleted_meanwhile() {
        let (_directory, store, mut snapshot) = library();
        store.enqueue(&[Change::Delete { ids: owned(&["a", "b"]) }]).expect("enqueue");
        snapshot.assets.remove(0);
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!(ids(&store, &Scope::Library), ["b"]);
    }

    #[test]
    fn rejecting_a_change_keeps_the_ones_after_it() {
        let (_directory, store, _) = library();
        store.enqueue(&[Change::Favorite { ids: owned(&["a"]), favorite: true }]).expect("first");
        store.enqueue(&[Change::Favorite { ids: owned(&["a"]), favorite: false }]).expect("second");
        store.enqueue(&[Change::Trash { ids: owned(&["b"]) }]).expect("third");
        let (first, _) = store.next_change().expect("next").expect("queued");
        store.reject(first).expect("reject");
        assert_eq!(ids(&store, &Scope::Favorites), Vec::<String>::new(), "the second change still holds");
        assert_eq!(ids(&store, &Scope::Trash), ["b"]);
        assert_eq!(store.pending_changes().expect("pending"), 2);
        store.reject(first).expect("rejecting twice changes nothing");
        assert_eq!(store.pending_changes().expect("pending"), 2);
    }

    #[test]
    fn a_refused_change_goes_back_to_what_the_server_sent_last() {
        let (_directory, store, mut snapshot) = library();
        store
            .enqueue(&[
                Change::Favorite { ids: owned(&["a", "c"]), favorite: true },
                Change::Archive { ids: owned(&["a", "b"]), archived: true },
                Change::Trash { ids: owned(&["b", "c"]) },
            ])
            .expect("enqueue");
        // Someone else did the same to the first of each meanwhile.
        snapshot.assets[0].is_favorite = true;
        snapshot.assets[0].visibility = Visibility::Archive;
        snapshot.assets[1].is_trashed = true;
        let epoch = store.begin_refresh();
        store.apply(&snapshot, epoch).expect("apply");
        for _ in 0..3 {
            store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        }
        assert_eq!(ids(&store, &Scope::Favorites), ["a"]);
        assert_eq!(ids(&store, &Scope::Archive), ["c", "a"]);
        assert_eq!(ids(&store, &Scope::Trash), ["b"]);
    }

    #[test]
    fn a_change_sent_before_a_restart_shows_until_the_next_refresh() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        let snapshot = Snapshot { assets: vec![asset("a", "2026-01-01T10:00:00Z")], ..Snapshot::default() };
        {
            let store = Store::open(&path).expect("store");
            store.apply(&snapshot, store.begin_refresh()).expect("apply");
            store.enqueue(&[Change::Favorite { ids: owned(&["a"]), favorite: true }]).expect("favourite");
            store.complete(store.next_change().expect("next").expect("queued").0).expect("sent");
        }
        let store = Store::open(&path).expect("reopen");
        store.enqueue(&[Change::Archive { ids: owned(&["a"]), archived: true }]).expect("archive");
        store.reject(store.next_change().expect("next").expect("queued").0).expect("reject");
        assert_eq!((ids(&store, &Scope::Favorites), all_changes(&store)), (owned(&["a"]), 1));

        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        assert_eq!((ids(&store, &Scope::Favorites), all_changes(&store)), (vec![], 0), "someone took it back since");
    }

    #[test]
    fn a_refresh_keeps_what_the_server_did_not_have_when_it_began() {
        let (_directory, store, snapshot) = library();
        store.enqueue(&[Change::Favorite { ids: owned(&["a"]), favorite: true }]).expect("enqueue");
        store.enqueue(&[Change::Trash { ids: owned(&["c"]) }]).expect("enqueue");

        // Begun while both were queued: neither is in what the server sends.
        let epoch = store.begin_refresh();
        let (first, _) = store.next_change().expect("next").expect("queued");
        store.complete(first).expect("sent");
        store.apply(&snapshot, epoch).expect("apply");
        assert_eq!(ids(&store, &Scope::Favorites), ["b", "a"]);
        assert_eq!(ids(&store, &Scope::Trash), ["c"]);
        assert_eq!((store.pending_changes().expect("pending"), all_changes(&store)), (1, 2));

        // Begun after the favourite arrived: the server's answer counts, the sent change goes.
        let epoch = store.begin_refresh();
        store.apply(&snapshot, epoch).expect("apply");
        assert_eq!(ids(&store, &Scope::Favorites), ["b"]);
        assert_eq!(ids(&store, &Scope::Trash), ["c"], "still queued");
        assert_eq!(all_changes(&store), 1);
    }

    #[test]
    fn fetched_album_members_keep_queued_changes() {
        let (_directory, store, _) = library();
        store.enqueue(&[Change::AddToAlbum { album: "album".to_owned(), ids: owned(&["b"]) }]).expect("add");
        store.enqueue(&[Change::RemoveFromAlbum { album: "album".to_owned(), ids: owned(&["a"]) }]).expect("remove");
        store.set_members(Collection::Album("album"), &owned(&["a", "c"]), 2).expect("members");
        assert_eq!(ids(&store, &Scope::Album("album".to_owned())), ["c", "b"]);
    }

    #[test]
    fn what_was_added_to_an_album_stays_until_its_members_are_fetched_again() {
        let (_directory, store, mut snapshot) = library();
        let album = Scope::Album("album".to_owned());
        store.enqueue(&[Change::AddToAlbum { album: "album".to_owned(), ids: owned(&["b"]) }]).expect("add");
        store.enqueue(&[Change::RemoveFromAlbum { album: "album".to_owned(), ids: owned(&["a"]) }]).expect("remove");
        for _ in 0..2 {
            store.complete(store.next_change().expect("next").expect("queued").0).expect("sent");
        }
        // The album itself comes with the refresh, its members do not.
        snapshot.albums[0].updated_at = Timestamp::from_str("2026-01-02T00:00:00Z").expect("t");
        store.apply(&snapshot, store.begin_refresh()).expect("apply");
        assert_eq!((ids(&store, &album), all_changes(&store)), (owned(&["b"]), 0));
        store.set_members(Collection::Album("album"), &owned(&["c"]), 2).expect("members");
        assert_eq!(ids(&store, &album), ["c"]);
    }

    #[test]
    fn learns_what_an_album_held_before_the_queue_of_an_earlier_store() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let connection = Connection::open(&path).expect("open");
            for migration in &MIGRATIONS[..11] {
                connection.execute_batch(migration).expect("earlier version");
            }
            connection.pragma_update(None, "user_version", 11).expect("version");
            let change = |kind: &str, ids: &[&str], changed: &[&str], sent: Option<i64>| {
                let change = serde_json::json!({ "kind": kind, "album": "trip", "ids": ids });
                let undo = serde_json::json!({ "changed": changed, "removed": [] });
                connection
                    .execute(
                        "INSERT INTO changes (change, undo, sent_epoch) VALUES (?1, ?2, ?3)",
                        params![change.to_string(), undo.to_string(), sent],
                    )
                    .expect("change");
            };
            connection
                .execute_batch(
                    "INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, color, is_video,
                        is_favorite, visibility, is_trashed)
                     SELECT value, 'me', -key, 0, 0, 1, 0, 0, 0, 'timeline', 0
                     FROM json_each('[\"sent\",\"had\",\"added\",\"removed\",\"back\"]');
                     INSERT INTO members (collection, asset_id, added_at)
                     VALUES ('album:trip', 'sent', 1), ('album:trip', 'had', 1), ('album:trip', 'added', NULL),
                        ('album:trip', 'back', NULL);",
                )
                .expect("data");
            change("add_to_album", &["sent"], &["sent"], Some(3));
            change("add_to_album", &["had", "added"], &["added"], None);
            change("remove_from_album", &["removed", "back"], &["removed", "back"], None);
            change("add_to_album", &["back"], &["back"], None);
        }
        let store = Store::open(&path).expect("migrate");
        let album = Scope::Album("trip".to_owned());
        assert_eq!(ids(&store, &album), ["back", "added", "had", "sent"]);
        while let Some((id, _)) = store.next_change().expect("next") {
            store.reject(id).expect("reject");
        }
        assert_eq!(ids(&store, &album), ["back", "removed", "had", "sent"], "the server had these");
    }

    #[test]
    fn descriptions_wait_in_the_queue() {
        let (_directory, store, _) = library();
        assert_eq!(store.pending_description("a").expect("none"), None);
        let describe = |text: &str| Change::Describe { id: "a".to_owned(), description: text.to_owned() };
        store.enqueue(&[describe("Snow")]).expect("enqueue");
        store.enqueue(&[describe("Snow on the hills")]).expect("enqueue");
        assert_eq!(store.pending_description("a").expect("pending").as_deref(), Some("Snow on the hills"));
        assert_eq!(store.pending_description("b").expect("other asset"), None);
        while let Some((id, _)) = store.next_change().expect("next") {
            store.complete(id).expect("sent");
        }
        assert_eq!(store.pending_description("a").expect("sent"), None, "the server has it");
    }

    #[test]
    fn the_queue_survives_reopening_until_sent_and_clearing_empties_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        {
            let store = Store::open(&path).expect("store");
            store.enqueue(&[Change::Trash { ids: owned(&["a"]) }]).expect("first");
            store.enqueue(&[Change::Trash { ids: owned(&["b"]) }]).expect("second");
            store.complete(store.next_change().expect("next").expect("queued").0).expect("sent");
        }
        let store = Store::open(&path).expect("reopen");
        assert_eq!((store.pending_changes().expect("pending"), all_changes(&store)), (1, 2));
        assert_eq!(
            store.next_change().expect("next").map(|(_, change)| change),
            Some(Change::Trash { ids: owned(&["b"]) })
        );
        store.apply(&Snapshot::default(), store.begin_refresh()).expect("apply");
        assert_eq!(all_changes(&store), 1, "the first refresh reflects what was sent before it");
        store.clear().expect("clear");
        assert_eq!(store.next_change().expect("next"), None);
    }

    #[test]
    fn reopening_an_existing_store_keeps_its_data() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("library.sqlite3");
        Store::open(&path)
            .expect("store")
            .apply(&Snapshot { assets: vec![asset("a", "2026-01-01T10:00:00Z")], ..Snapshot::default() }, 0)
            .expect("apply");
        let reopened = Store::open(&path).expect("reopen");
        assert_eq!(reopened.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline").len(), 1);
    }

    #[test]
    fn average_colour_falls_back_to_grey() {
        assert_eq!(average_color(None), 0x28_28_28);
        assert_eq!(average_color(Some("not base64!")), 0x28_28_28);
        let red = [[255_u8, 0, 0, 255]; 16].concat();
        let hash = Base64::encode_string(&thumbhash::rgba_to_thumb_hash(4, 4, &red));
        let color = average_color(Some(&hash));
        assert!(color >> 16 > 0xc0, "{color:06x}");
    }

    #[test]
    fn the_rendition_version_follows_the_thumbhash_and_stays_the_same_across_runs() {
        assert_eq!(rendition_version(None), 0x811c_9dc5);
        assert_eq!(rendition_version(Some("")), rendition_version(None));
        assert_eq!(rendition_version(Some("a")), 0xe40c_292c, "file names depend on it");
        assert_ne!(
            rendition_version(Some("1QcSHQRnh493V4dIh4eXh1h4kJUI")),
            rendition_version(Some("2QcSHQRnh493V4dIh4eXh1h4kJUI"))
        );
    }

    #[test]
    fn timeline_rows_carry_the_version_of_their_rendition() {
        let (_directory, store) = store();
        let mut shown = asset("a", "2026-01-01T10:00:00Z");
        shown.thumbhash = Some("1QcSHQRnh493V4dIh4eXh1h4kJUI".to_owned());
        store
            .apply(
                &Snapshot { assets: vec![shown.clone(), asset("b", "2026-01-02T10:00:00Z")], ..Snapshot::default() },
                0,
            )
            .expect("apply");
        let versions = |store: &Store| -> Vec<u32> {
            store
                .timeline(&Scope::Library, LibraryFilter::All, 0)
                .expect("timeline")
                .iter()
                .map(|row| row.version)
                .collect()
        };
        assert_eq!(versions(&store), [rendition_version(None), rendition_version(shown.thumbhash.as_deref())]);
        let key = store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline")[1].key;
        assert_eq!(store.version(key).expect("version"), Some(versions(&store)[1]));

        shown.thumbhash = Some("2QcSHQRnh493V4dIh4eXh1h4kJUI".to_owned());
        store
            .apply(&Snapshot { assets: vec![shown, asset("b", "2026-01-02T10:00:00Z")], ..Snapshot::default() }, 0)
            .expect("apply");

        assert_eq!(store.version(key).expect("version"), Some(rendition_version(Some("2QcSHQRnh493V4dIh4eXh1h4kJUI"))));
        assert_eq!(store.version(-1).expect("version"), None);
    }
}
