//! The store as the mirror of an Elea server: sync pages applied in order, each in one transaction with its cursor.

use std::cmp::Reverse;
use std::collections::HashSet;

use elea_editing::{Edits, Settings, file_size};
use elea_protocol::{
    AlbumEntry, AssetDisplay, AssetKind, AssetResource, AssetSummary, EditState, Library, LibraryKind, ResourceRole,
    Stack, Tombstone,
};
use rusqlite::{OptionalExtension, Transaction, params};
use time::OffsetDateTime;

use super::collections::Trait;
use super::edits::{EDIT_COLUMNS, made, read_edits};
use super::people::{put_face, put_person};
use super::{FIRST_KEY, Store, average_color, drop_changes, forget_deleted, lock, people, replay};
use crate::changes::Json;
use crate::elea::sync::SyncedPage;
use crate::error::Result;

/// Where the sync with the server stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncState {
    /// Where the next page starts; from the beginning without one.
    pub cursor: Option<String>,
    /// The pages bring everything again, and what they leave out goes after the last one.
    pub resyncing: bool,
}

/// What the sync records as seen while resyncing.
#[derive(Debug, Clone, Copy)]
enum Kind {
    User,
    Library,
    Stack,
    Asset,
    Album,
    AlbumAsset,
    Person,
    Face,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Library => "library",
            Self::Stack => "stack",
            Self::Asset => "asset",
            Self::Album => "album",
            Self::AlbumAsset => "album_asset",
            Self::Person => "person",
            Self::Face => "face",
        }
    }
}

impl Store {
    pub fn sync_state(&self) -> Result<SyncState> {
        let connection = lock(&self.reader);
        Ok(connection.query_row("SELECT cursor, resyncing FROM sync_state", [], |row| {
            Ok(SyncState { cursor: row.get(0)?, resyncing: row.get(1)? })
        })?)
    }

    /// Starts the sync over from the first page, keeping what the store holds until the last page shows what is
    /// gone. A resync that a crash interrupted goes on from where it stood.
    pub fn begin_resync(&self) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM resync_seen", [])?;
        transaction.execute("UPDATE sync_state SET cursor = NULL, resyncing = 1, is_complete = 0", [])?;
        transaction.commit()?;
        Ok(())
    }

    /// Applies one page: its tombstones, then its rows, then its cursor, with the queued changes on top again. After
    /// the last page, changes sent before the refresh of `epoch` began are dropped, and a resync removes what the
    /// pages did not bring.
    pub fn apply_page(&self, synced: &SyncedPage, epoch: i64) -> Result<()> {
        let SyncedPage { rows: page, edits, untold, tells_contents } = synced;
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let resyncing: bool = transaction.query_row("SELECT resyncing FROM sync_state", [], |row| row.get(0))?;
        // An asset that moved left one library and comes in the other, sometimes a page later; it keeps its key.
        transaction.execute_batch("CREATE TEMP TABLE IF NOT EXISTS departed (id TEXT PRIMARY KEY, key INTEGER)")?;
        // Under the queued changes, which come on top again below.
        people::show_faces_as_on_the_server(&transaction)?;
        for tombstone in &page.tombstones {
            bury(&transaction, tombstone)?;
        }
        let gone: HashSet<String> = page
            .tombstones
            .iter()
            .filter_map(|tombstone| match tombstone {
                Tombstone::Asset(gone) | Tombstone::Library(gone) => Some(gone.id.to_string()),
                _ => None,
            })
            .collect();
        if !gone.is_empty() {
            forget_deleted(&transaction, |id, library| {
                Ok(gone.contains(id) || library.is_some_and(|library| gone.contains(library)))
            })?;
        }
        let seen = |kind: Kind, id: &str| -> rusqlite::Result<()> {
            if resyncing {
                transaction.execute(
                    "INSERT OR IGNORE INTO resync_seen (kind, id) VALUES (?1, ?2)",
                    params![kind.name(), id],
                )?;
            }
            Ok(())
        };
        for user in &page.users {
            let id = user.id.to_string();
            transaction.execute(
                "INSERT INTO users (id, name) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET name = excluded.name",
                params![id, user.name],
            )?;
            seen(Kind::User, &id)?;
        }
        for library in &page.libraries {
            put_library(&transaction, library)?;
            seen(Kind::Library, &library.id.to_string())?;
        }
        for stack in &page.stacks {
            put_stack(&transaction, stack)?;
            seen(Kind::Stack, &stack.id.to_string())?;
        }
        for asset in &page.assets {
            put_asset(&transaction, asset, edits.get(&asset.id), !untold.contains(&asset.id))?;
            seen(Kind::Asset, &asset.id.to_string())?;
        }
        for album in &page.albums {
            let id = album.id.to_string();
            transaction.execute(
                "INSERT INTO albums (id, name, description, asset_count, updated_at, shared, summarized_here)
                 VALUES (?1, ?2, '', 0, ?3, 0, 1)
                 ON CONFLICT (id) DO UPDATE SET name = excluded.name",
                params![id, album.name, album.created_at.unix_timestamp()],
            )?;
            seen(Kind::Album, &id)?;
        }
        for entry in &page.album_assets {
            put_album_entry(&transaction, entry)?;
            seen(Kind::AlbumAsset, &format!("{}/{}", entry.album_id, entry.asset_id))?;
        }
        for person in &page.people {
            put_person(&transaction, person)?;
            seen(Kind::Person, &person.id.to_string())?;
        }
        for face in &page.faces {
            put_face(&transaction, face)?;
            seen(Kind::Face, &face.id.to_string())?;
        }
        transaction.execute(
            "UPDATE sync_state SET cursor = ?1, tells_contents = tells_contents OR ?2, is_complete = is_complete OR ?3",
            params![page.cursor, tells_contents, !page.has_more],
        )?;
        if !page.has_more {
            if resyncing {
                remove_unseen(&transaction)?;
            }
            // Not with their asset: when it only moved, a page before may have brought them again.
            transaction.execute(
                "DELETE FROM faces
                 WHERE asset_id IN (SELECT id FROM departed) AND asset_id NOT IN (SELECT id FROM assets)",
                [],
            )?;
            transaction.execute("DELETE FROM departed", [])?;
            drop_changes(&transaction, "sent_epoch <= ?1", epoch)?;
        }
        replay(&transaction)?;
        transaction.commit()?;
        Ok(())
    }
}

fn bury(transaction: &Transaction<'_>, tombstone: &Tombstone) -> rusqlite::Result<()> {
    match tombstone {
        Tombstone::Library(gone) => {
            let id = gone.id.to_string();
            transaction.execute(
                "DELETE FROM members WHERE asset_id IN (SELECT id FROM assets WHERE server_library_id = ?1)",
                [&id],
            )?;
            transaction.execute(
                "DELETE FROM resources WHERE asset_id IN (SELECT id FROM assets WHERE server_library_id = ?1)",
                [&id],
            )?;
            // Without a key, which only one that moved keeps.
            transaction.execute(
                "INSERT OR IGNORE INTO departed (id) SELECT id FROM assets WHERE server_library_id = ?1",
                [&id],
            )?;
            transaction.execute("DELETE FROM assets WHERE server_library_id = ?1", [&id])?;
            transaction.execute("DELETE FROM people WHERE library_id = ?1", [&id])?;
            // Those a queued change showed there already.
            transaction.execute("UPDATE assets SET library_id = server_library_id WHERE library_id = ?1", [&id])?;
            transaction.execute("DELETE FROM stacks WHERE library_id = ?1", [&id])?;
            transaction.execute("DELETE FROM libraries WHERE id = ?1", [&id])?;
        }
        Tombstone::Asset(gone) => {
            let id = gone.id.to_string();
            transaction
                .execute("INSERT OR REPLACE INTO departed (id, key) SELECT id, key FROM assets WHERE id = ?1", [&id])?;
            transaction.execute("DELETE FROM members WHERE asset_id = ?1", [&id])?;
            transaction.execute("DELETE FROM resources WHERE asset_id = ?1", [&id])?;
            transaction.execute("DELETE FROM assets WHERE id = ?1", [&id])?;
        }
        Tombstone::Stack(gone) => {
            let id = gone.id.to_string();
            transaction.execute("UPDATE assets SET stack_id = NULL WHERE stack_id = ?1", [&id])?;
            transaction.execute("DELETE FROM stacks WHERE id = ?1", [&id])?;
        }
        Tombstone::Album(gone) => {
            let id = gone.id.to_string();
            transaction.execute("DELETE FROM members WHERE collection = ?1", [album_collection(&id)])?;
            transaction.execute("DELETE FROM albums WHERE id = ?1", [&id])?;
        }
        Tombstone::AlbumAsset(gone) => {
            transaction.execute(
                "DELETE FROM members WHERE collection = ?1 AND asset_id = ?2",
                [album_collection(&gone.album_id.to_string()), gone.asset_id.to_string()],
            )?;
        }
        Tombstone::Person(gone) => {
            transaction.execute("DELETE FROM people WHERE id = ?1", [gone.id.to_string()])?;
        }
        Tombstone::Face(gone) => {
            transaction.execute("DELETE FROM faces WHERE id = ?1", [gone.id.to_string()])?;
        }
        Tombstone::LibraryFaces(gone) => {
            transaction.execute(
                "DELETE FROM faces WHERE asset_id IN (SELECT id FROM assets WHERE server_library_id = ?1)",
                [gone.id.to_string()],
            )?;
        }
        // Of a kind only a newer server knows.
        Tombstone::Unknown => {}
    }
    Ok(())
}

fn put_library(transaction: &Transaction<'_>, library: &Library) -> rusqlite::Result<()> {
    let id = library.id.to_string();
    let kind = match library.kind {
        LibraryKind::Personal => "personal",
        LibraryKind::Shared => "shared",
    };
    transaction.execute(
        "INSERT INTO libraries (id, kind, name) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET kind = excluded.kind, name = excluded.name",
        params![id, kind, library.name],
    )?;
    transaction.execute("DELETE FROM library_members WHERE library_id = ?1", [&id])?;
    let mut insert = transaction
        .prepare_cached("INSERT INTO library_members (library_id, position, user_id) VALUES (?1, ?2, ?3)")?;
    for (position, member) in (0_i64..).zip(&library.members) {
        insert.execute(params![id, position, member.id.to_string()])?;
    }
    Ok(())
}

fn put_stack(transaction: &Transaction<'_>, stack: &Stack) -> rusqlite::Result<()> {
    let kind = match stack.kind {
        elea_protocol::StackKind::Burst => "burst",
        elea_protocol::StackKind::Bracket => "bracket",
    };
    transaction.execute(
        "INSERT INTO stacks (id, library_id, kind, key_asset_id, server_key_asset_id) VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT (id) DO UPDATE SET library_id = excluded.library_id, kind = excluded.kind,
            key_asset_id = excluded.key_asset_id, server_key_asset_id = excluded.server_key_asset_id",
        params![stack.id.to_string(), stack.library_id.to_string(), kind, stack.key_asset_id.to_string()],
    )?;
    Ok(())
}

/// What the store knows of the picture the server shows of an asset.
struct ServerPicture {
    edits: Edits,
    rendering: Option<String>,
    file_thumbhash: Option<String>,
}

/// Which edit the server's picture shows, `edit` being the one the asset has. While the server draws, it is the one it
/// had before, which the store knows unless it never saw it. That one, and one the server could not draw, then counts
/// as the asset's edit, so the server's picture is shown for what it is.
fn server_picture(
    transaction: &Transaction<'_>,
    asset: &AssetSummary,
    edit: Option<&Settings>,
    file: Option<&AssetResource>,
) -> rusqlite::Result<ServerPicture> {
    let sql = format!(
        "SELECT a.rendering_id, a.file_thumbhash, {EDIT_COLUMNS} FROM assets a
         WHERE a.id = ?1 AND a.file_id IS ?2"
    );
    let known = transaction
        .prepare_cached(&sql)?
        .query_row(params![asset.id.to_string(), file.map(|file| file.id.to_string())], |row| {
            Ok(ServerPicture { rendering: row.get(0)?, file_thumbhash: row.get(1)?, edits: read_edits(row, 2)? })
        })
        .optional()?;
    let size = asset.width.zip(asset.height).filter(|(width, height)| *width > 0 && *height > 0);
    let state = asset.edit.as_ref().map(|edit| edit.state);
    let shown = edit.cloned();
    let Some(rendering) = asset.edit.as_ref().and_then(|edit| edit.rendering.as_ref()) else {
        let drawn = shown.clone().filter(|_| state == Some(EditState::Failed));
        let edits = Edits { shown, drawn, file: size };
        return Ok(ServerPicture { edits, rendering: None, file_thumbhash: asset.thumbhash.clone() });
    };
    let id = rendering.id.to_string();
    let (known_file, file_thumbhash) =
        known.as_ref().map_or((None, None), |known| (known.edits.file, known.file_thumbhash.clone()));
    let before = known.filter(|known| state == Some(EditState::Pending) && known.rendering.as_ref() == Some(&id));
    let drawn = before.map_or_else(|| shown.clone(), |known| known.edits.drawn);
    let size = known_file.or_else(|| {
        let told = file.and_then(|file| file.width.zip(file.height));
        let is_drawn = state == Some(EditState::Ready);
        is_drawn.then(|| file_size(&Settings::geometry_of(edit), (rendering.width, rendering.height), told)).flatten()
    });
    Ok(ServerPicture { edits: Edits { shown, drawn, file: size }, rendering: Some(id), file_thumbhash })
}

/// The file the server shows an asset from, its edit aside, chosen as the server does.
fn file_of(asset: &AssetSummary) -> Option<&AssetResource> {
    let rendering = asset.edit.as_ref().and_then(|edit| edit.rendering.as_ref()).map(|rendering| rendering.id);
    let (full, plain) = match asset.kind {
        AssetKind::Video => (ResourceRole::FullSizeVideo, ResourceRole::Video),
        AssetKind::Image => (ResourceRole::FullSizePhoto, ResourceRole::Photo),
    };
    let rank = |file: &AssetResource| match file.role {
        ResourceRole::Photo | ResourceRole::AlternatePhoto if asset.display == AssetDisplay::Raw && file.camera_raw => {
            0
        }
        role if role == full && !file.camera_raw => 1,
        role if role == plain && !file.camera_raw => 2,
        _ if file.id == asset.primary_resource_id => 3,
        _ => 4,
    };
    let files = asset.resources.iter().filter(|file| Some(file.id) != rendering);
    files.min_by_key(|file| (rank(file), Reverse(file.id)))
}

/// The photo as it was taken, when the asset shows what a phone or another program made of it before it arrived.
fn untouched<'a>(asset: &'a AssetSummary, shown: &AssetResource) -> Option<&'a AssetResource> {
    // The RAW of a pair is chosen as such, and is as the camera took it.
    if asset.kind != AssetKind::Image || shown.camera_raw {
        return None;
    }
    let is_edit = shown.role == ResourceRole::FullSizePhoto;
    let earlier = asset.resources.iter().filter(|file| {
        file.role == ResourceRole::Photo && file.id != shown.id && (is_edit || (!file.camera_raw && file.id < shown.id))
    });
    earlier.min_by_key(|file| (file.camera_raw, file.id))
}

/// When an asset was taken by the clock there, as UTC and an offset with the fraction in nanoseconds; when it arrived if
/// nobody knows.
fn taken(asset: &AssetSummary) -> (i64, i64, u32) {
    match asset.capture {
        Some(capture) => {
            let offset = i64::from(capture.offset_seconds.unwrap_or(0));
            (capture.local.assume_utc().unix_timestamp() - offset, offset, capture.local.nanosecond())
        }
        None => (asset.created_at.unix_timestamp(), 0, 0),
    }
}

/// Writes an asset with its resources, keeping the local key of an asset the store has or had until this sync.
/// `is_told` says whether the server told what it is besides its kind.
fn put_asset(
    transaction: &Transaction<'_>,
    asset: &AssetSummary,
    edit: Option<&Settings>,
    is_told: bool,
) -> rusqlite::Result<()> {
    let id = asset.id.to_string();
    let (taken_at, utc_offset, taken_nanos) = taken(asset);
    let ratio = match (asset.width, asset.height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => f64::from(width) / f64::from(height),
        _ => 1.0,
    };
    // The sync carries the place, not where exactly the asset was taken, so it stands where the place is.
    let place = asset.place.as_ref();
    let german = place.and_then(|place| place.de.as_ref());
    let geometry = asset.edit.as_ref().and_then(|edit| edit.rendering.as_ref()?.geometry_id);
    let state = asset.edit.as_ref().map(|edit| match edit.state {
        EditState::Pending => "pending",
        EditState::Ready => "ready",
        EditState::Failed => "failed",
    });
    let file = file_of(asset);
    let ServerPicture { edits, rendering, file_thumbhash } = server_picture(transaction, asset, edit, file)?;
    let untouched = file.and_then(|file| untouched(asset, file));
    transaction
        .prepare_cached(&format!(
            "INSERT INTO assets (id, owner_id, taken_at, utc_offset, uploaded_at, ratio, thumbhash, color, is_video,
                duration_ms, is_favorite, visibility, is_trashed, live_video_id, library_id, stack_id,
                primary_resource_id, city, country_code, latitude, longitude, server_library_id, is_dated, taken_nanos,
                server_is_favorite, server_visibility, server_is_trashed, geometry_id, server_ratio, edit, server_edit,
                drawn_edit, rendering_id, edit_state, file_width, file_height, file_thumbhash, made, file_id,
                untouched_id, untouched_type, region, city_de, region_de, traits, server_traits, own_edit_at,
                server_own_edit_at, place_id, key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21,
                ?15, ?22, ?23, ?11, ?12, ?13, ?24, ?25, ?26, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33,
                ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?40, ?41, ?41, ?42,
                IFNULL((SELECT key FROM departed WHERE id = ?1 AND key NOT IN (SELECT key FROM assets)), {FIRST_KEY}))
             ON CONFLICT (id) DO UPDATE SET owner_id = excluded.owner_id, taken_at = excluded.taken_at,
                utc_offset = excluded.utc_offset, uploaded_at = excluded.uploaded_at, ratio = excluded.ratio,
                thumbhash = excluded.thumbhash, color = excluded.color, is_video = excluded.is_video,
                duration_ms = excluded.duration_ms, is_favorite = excluded.is_favorite,
                visibility = excluded.visibility, is_trashed = excluded.is_trashed,
                live_video_id = excluded.live_video_id, library_id = excluded.library_id,
                server_library_id = excluded.server_library_id,
                stack_id = excluded.stack_id, primary_resource_id = excluded.primary_resource_id,
                city = excluded.city, country_code = excluded.country_code, latitude = excluded.latitude,
                longitude = excluded.longitude, is_dated = excluded.is_dated,
                taken_nanos = excluded.taken_nanos, server_is_favorite = excluded.server_is_favorite,
                server_visibility = excluded.server_visibility, server_is_trashed = excluded.server_is_trashed,
                geometry_id = excluded.geometry_id, server_ratio = excluded.server_ratio, edit = excluded.edit,
                server_edit = excluded.server_edit, drawn_edit = excluded.drawn_edit,
                rendering_id = excluded.rendering_id, edit_state = excluded.edit_state,
                file_width = excluded.file_width, file_height = excluded.file_height,
                file_thumbhash = excluded.file_thumbhash, made = excluded.made,
                file_id = excluded.file_id, untouched_id = excluded.untouched_id, untouched_type = excluded.untouched_type,
                region = excluded.region, city_de = excluded.city_de, region_de = excluded.region_de,
                traits = excluded.traits, server_traits = excluded.server_traits, own_edit_at = excluded.own_edit_at,
                server_own_edit_at = excluded.server_own_edit_at, place_id = excluded.place_id",
        ))?
        .execute(params![
            id,
            asset.contributor_id.to_string(),
            taken_at,
            utc_offset,
            asset.created_at.unix_timestamp(),
            edits.ratio(ratio),
            asset.thumbhash,
            average_color(asset.thumbhash.as_deref()),
            asset.kind == AssetKind::Video,
            asset.duration_ms.and_then(|duration| i64::try_from(duration).ok()),
            asset.favourite,
            if asset.archived { "archive" } else { "timeline" },
            asset.trashed_at.is_some(),
            asset.live_photo.then_some(&id),
            asset.library_id.to_string(),
            asset.stack_id.map(|stack| stack.to_string()),
            asset.primary_resource_id.to_string(),
            place.map(|place| &place.city),
            place.map(|place| &place.country_code),
            place.map(|place| place.latitude),
            place.map(|place| place.longitude),
            asset.capture.is_some(),
            taken_nanos,
            geometry.map(|geometry| geometry.to_string()),
            ratio,
            edits.shown.as_ref().map(Json),
            edits.drawn.as_ref().map(Json),
            rendering,
            state,
            edits.file.map(|(width, _)| width),
            edits.file.map(|(_, height)| height),
            file_thumbhash,
            made(&edits),
            file.map(|file| file.id.to_string()),
            untouched.map(|file| file.id.to_string()),
            untouched.map(|file| file.mime_type.as_deref().unwrap_or_default()),
            place.map(|place| &place.region),
            german.map(|names| &names.city),
            german.map(|names| &names.region),
            is_told.then(|| Trait::of(asset)),
            asset.own_edit_at.map(OffsetDateTime::unix_timestamp),
            place.map(|place| place.id),
        ])?;
    put_resources(transaction, &id, &asset.resources)
}

fn put_resources(transaction: &Transaction<'_>, asset: &str, resources: &[AssetResource]) -> rusqlite::Result<()> {
    transaction.execute("DELETE FROM resources WHERE asset_id = ?1", [asset])?;
    let mut insert = transaction.prepare_cached(
        "INSERT INTO resources (id, asset_id, sha256, original_filename) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET asset_id = excluded.asset_id, sha256 = excluded.sha256,
            original_filename = excluded.original_filename",
    )?;
    for resource in resources {
        insert.execute(params![resource.id.to_string(), asset, resource.sha256, resource.original_filename])?;
    }
    Ok(())
}

fn put_album_entry(transaction: &Transaction<'_>, entry: &AlbumEntry) -> rusqlite::Result<()> {
    transaction.execute(
        "INSERT INTO members (collection, asset_id, added_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (collection, asset_id) DO UPDATE SET added_at = excluded.added_at, on_server = 1, is_shown = 1",
        params![
            album_collection(&entry.album_id.to_string()),
            entry.asset_id.to_string(),
            entry.added_at.unix_timestamp()
        ],
    )?;
    Ok(())
}

/// Ends a resync: what its pages did not bring is gone on the server.
fn remove_unseen(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    let mut unseen =
        transaction.prepare("SELECT NOT EXISTS (SELECT 1 FROM resync_seen WHERE kind = ?1 AND id = ?2)")?;
    forget_deleted(transaction, |id, _| unseen.query_row([Kind::Asset.name(), id], |row| row.get(0)))?;
    transaction.execute_batch(
        "DELETE FROM users WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'user');
         DELETE FROM libraries WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'library');
         DELETE FROM stacks WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'stack');
         DELETE FROM assets WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'asset');
         UPDATE assets SET library_id = server_library_id WHERE library_id NOT IN (SELECT id FROM libraries);
         DELETE FROM resources WHERE asset_id NOT IN (SELECT id FROM assets);
         DELETE FROM albums WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'album');
         DELETE FROM members WHERE NOT EXISTS (
            SELECT 1 FROM resync_seen s
            WHERE s.kind = 'album_asset' AND s.id = substr(members.collection, 7) || '/' || members.asset_id);
         DELETE FROM people WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'person');
         DELETE FROM faces WHERE id NOT IN (SELECT id FROM resync_seen WHERE kind = 'face');
         DELETE FROM resync_seen;
         UPDATE sync_state SET resyncing = 0;",
    )
}

fn album_collection(album_id: &str) -> String {
    crate::store::Collection::Album(album_id).key()
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};
    use uuid::Uuid;

    use super::*;
    use crate::changes::Change;
    use crate::error::Error;
    use crate::model::{LibraryFilter, Moved, Scope, Whereabouts, flags};

    fn file(id: Uuid, role: &str, raw: bool) -> Value {
        json!({
            "id": id, "role": role, "sha256": "00", "size": 1, "originalFilename": null,
            "mimeType": if raw { "image/x-adobe-dng" } else { "image/heic" }, "width": null, "height": null,
            "durationMs": null, "cameraRaw": raw, "createdAt": "2026-12-20T10:00:00Z",
        })
    }

    #[test]
    fn knows_the_photo_as_it_was_taken_when_it_came_with_an_edit() {
        let home = Household::new();
        let [first, second, third] = std::array::from_fn(|_| Uuid::now_v7());
        let untouched = |files: &[Value], kind: &str, display: &str| {
            let id = Uuid::now_v7();
            let mut asset = home.asset(id, false, home.anna);
            (asset["primaryResourceId"], asset["resources"]) = (json!(first), json!(files));
            (asset["kind"], asset["display"]) = (json!(kind), json!(display));
            home.sync(&json!({ "assets": [asset] }));
            home.store.photo_source(home.key(id)).expect("source").expect("the photo").untouched
        };
        let of_photo = |files: &[Value]| untouched(files, "image", "processed");
        let is = |id: Uuid, kind: &str| Some((id.to_string(), kind.to_owned()));
        let [photo, edit] = ["photo", "fullSizePhoto"];

        let of_phone = [file(first, photo, true), file(third, photo, false), file(second, edit, false)];
        assert_eq!(of_photo(&of_phone), is(third, "image/heic"), "whenever it arrived");
        assert_eq!(untouched(&of_phone, "video", "processed"), None);
        assert_eq!(untouched(&of_phone, "image", "raw"), None, "the RAW is chosen, not edited");
        let of_raw = [file(first, photo, true), file(second, edit, false)];
        assert_eq!(of_photo(&of_raw), is(first, "image/x-adobe-dng"));
        let one_by_one = [file(third, photo, false), file(first, photo, false), file(second, photo, false)];
        assert_eq!(of_photo(&one_by_one), is(first, "image/heic"));

        assert_eq!(of_photo(&[file(first, photo, false), file(second, "alternatePhoto", true)]), None);
        assert_eq!(of_photo(&[file(first, edit, false)]), None);
        assert_eq!(of_photo(&[]), None);
    }

    /// A store of `anna`, who shares a library with `ben`.
    pub(in crate::store) struct Household {
        pub store: Store,
        _directory: tempfile::TempDir,
        pub anna: Uuid,
        pub ben: Uuid,
        pub personal: Uuid,
        pub shared: Uuid,
    }

    impl Household {
        pub fn new() -> Self {
            let directory = tempfile::tempdir().expect("temp dir");
            let store = Store::open(&directory.path().join("library.sqlite3")).expect("store");
            let [anna, ben, personal, shared] = std::array::from_fn(|_| Uuid::now_v7());
            let household = Self { store, _directory: directory, anna, ben, personal, shared };
            household.sync(&json!({ "libraries": [
                { "id": personal, "kind": "personal", "name": null, "members": [{ "id": anna, "name": "Anna" }] },
                { "id": shared, "kind": "shared", "name": "Family", "members": [
                    { "id": anna, "name": "Anna" }, { "id": ben, "name": "Ben" },
                ] },
            ] }));
            household
        }

        /// Syncs one page holding `rows` and nothing else.
        pub fn sync(&self, rows: &Value) {
            let epoch = self.store.begin_refresh();
            self.sync_since(epoch, rows);
        }

        pub fn sync_since(&self, epoch: i64, rows: &Value) {
            let mut page = json!({
                "users": [], "libraries": [], "stacks": [], "assets": [], "albums": [], "albumAssets": [],
                "tombstones": [], "cursor": "1", "hasMore": false, "trashDays": 30,
            });
            for (name, value) in rows.as_object().expect("rows by kind") {
                page[name] = value.clone();
            }
            let page = SyncedPage::read(page.to_string().as_bytes()).expect("a page");
            self.store.apply_page(&page, epoch).expect("apply");
        }

        /// An asset as the server sends it.
        pub fn asset(&self, id: Uuid, shared: bool, contributor: Uuid) -> Value {
            let resource = Uuid::now_v7();
            json!({
                "id": id, "libraryId": if shared { self.shared } else { self.personal }, "contributorId": contributor,
                "kind": "image", "capture": null, "place": null, "width": 4, "height": 3, "durationMs": null,
                "livePhoto": false, "cameraPhoto": true, "favourite": false, "archived": false, "caption": null, "trashedAt": null,
                "trashedBy": null, "display": "processed", "primaryResourceId": resource, "stackId": null,
                "thumbhash": null, "createdAt": "2026-12-20T10:00:00Z", "resources": [],
            })
        }

        /// Gives an asset of [`Household::asset`] a file, by whose hash others are its copies.
        pub fn set_file(asset: &mut Value, sha256: &str) {
            asset["resources"] = json!([{
                "id": asset["primaryResourceId"], "role": "photo", "sha256": sha256, "size": 1,
                "originalFilename": null, "mimeType": null, "width": null, "height": null, "durationMs": null,
                "cameraRaw": false, "createdAt": "2026-12-20T10:00:00Z",
            }]);
        }

        /// A burst as the server sends it.
        pub fn stack(&self, id: Uuid, shared: bool, key: Uuid) -> Value {
            let library = if shared { self.shared } else { self.personal };
            json!({ "id": id, "libraryId": library, "kind": "burst", "keyAssetId": key })
        }

        /// Syncs a new asset and returns its id and key.
        pub fn add(&self, shared: bool, contributor: Uuid) -> (Uuid, i64) {
            let id = Uuid::now_v7();
            self.sync(&json!({ "assets": [self.asset(id, shared, contributor)] }));
            (id, self.key(id))
        }

        pub fn key(&self, id: Uuid) -> i64 {
            let sql = "SELECT key FROM assets WHERE id = ?1";
            lock(&self.store.reader).query_row(sql, [id.to_string()], |row| row.get(0)).expect("the asset")
        }

        pub fn id(&self, key: i64) -> Uuid {
            let id = self.store.asset_id(key).expect("id").expect("known");
            Uuid::parse_str(&id).expect("an Elea id")
        }

        pub fn move_to(&self, shared: bool, keys: &[i64]) -> Result<Moved> {
            self.store.enqueue_move(keys, shared, &self.anna.to_string(), 1000)
        }

        /// The keys the timeline shows from the shared library, or the personal one.
        fn shown(&self, shared: bool) -> Vec<i64> {
            let filter = if shared { LibraryFilter::Shared } else { LibraryFilter::Personal };
            let rows = self.store.timeline(&Scope::Library, filter, 0).expect("timeline");
            let mut keys: Vec<i64> = rows.iter().map(|row| row.key).collect();
            keys.sort_unstable();
            keys
        }

        /// The next change to send, which the server is taken to have.
        pub fn send(&self) -> i64 {
            let (id, _) = self.store.next_change().expect("next").expect("queued");
            self.store.complete(id).expect("complete");
            id
        }

        /// The server refuses the next change.
        pub fn refuse(&self) {
            let (id, _) = self.store.next_change().expect("next").expect("queued");
            self.store.reject(id).expect("reject");
        }
    }

    #[test]
    fn what_a_newer_server_adds_to_a_page_is_skipped_and_the_rest_applies() {
        let home = Household::new();
        let ((gone, gone_key), (_, kept)) = (home.add(false, home.anna), home.add(false, home.anna));
        let new = Uuid::now_v7();

        home.sync(&json!({
            "tombstones": [
                { "kind": "somethingNewer", "id": kept, "albumId": 7 }, { "kind": "somethingWithoutId" },
                { "kind": "asset", "id": gone },
            ],
            "somethingNewer": [{ "id": new }],
            "assets": [home.asset(new, false, home.anna)],
            "cursor": "42",
        }));

        assert_eq!(home.shown(false), [kept, home.key(new)]);
        assert_ne!(gone_key, kept);
        assert_eq!(home.store.sync_state().expect("state").cursor.as_deref(), Some("42"), "the next sync goes on");
    }

    #[test]
    fn a_known_tombstone_that_names_nothing_is_an_error() {
        assert!(serde_json::from_value::<Tombstone>(json!({ "kind": "asset" })).is_err());
    }

    #[test]
    fn another_account_gets_none_of_the_keys_the_app_may_still_hold() {
        let home = Household::new();
        let keys = [home.add(false, home.anna).1, home.add(false, home.anna).1];
        home.store.clear().expect("clear");
        let next = [home.add(false, home.ben).1, home.add(false, home.ben).1];
        assert!(next.iter().all(|key| !keys.contains(key)), "{next:?} after {keys:?}");
    }

    #[test]
    fn a_move_shows_at_once_and_leaves_out_what_is_there_already() {
        let home = Household::new();
        let (first, second) = (home.add(false, home.anna), home.add(true, home.ben));

        let moved = home.move_to(true, &[first.1, second.1, 4711]).expect("move");

        assert_eq!(moved, Moved { keys: vec![first.1], reversible: true });
        assert_eq!((home.shown(false), home.shown(true)), (vec![], vec![first.1, second.1]));
        assert!(home.store.origin(first.1).expect("origin").expect("an origin").shared);
        let (_, change) = home.store.next_change().expect("next").expect("queued");
        assert_eq!(change, Change::Move { ids: vec![first.0.to_string()], shared: true });

        assert_eq!(home.move_to(true, &[first.1]).expect("again").keys, Vec::<i64>::new());
        assert_eq!(home.store.pending_changes().expect("pending"), 1, "nothing to move, nothing queued");
        assert_eq!(home.move_to(false, &[first.1]).expect("back").keys, [first.1]);
        assert_eq!(home.shown(false), [first.1]);
    }

    #[test]
    fn a_move_is_queued_in_parts_the_server_takes() {
        let home = Household::new();
        let keys: Vec<i64> = (0..5).map(|_| home.add(false, home.anna).1).collect();
        let moved = home.store.enqueue_move(&keys, true, &home.anna.to_string(), 2).expect("move");
        assert_eq!(moved.keys, keys);
        assert_eq!(home.store.pending_changes().expect("pending"), 3);
        assert_eq!(home.shown(true), keys);
    }

    #[test]
    fn nothing_moves_when_one_asset_cannot() {
        let home = Household::new();
        let (mine, bens) = (home.add(true, home.anna), home.add(true, home.ben));
        let (personal, trashed) = (home.add(false, home.anna), home.add(false, home.anna));
        home.store.enqueue(&[Change::Trash { ids: vec![trashed.0.to_string()] }]).expect("trash");

        assert!(matches!(home.move_to(false, &[mine.1, bens.1]), Err(Error::Unmovable)), "ben added one");
        assert!(matches!(home.move_to(true, &[personal.1, trashed.1]), Err(Error::Unmovable)), "one is in the trash");

        assert_eq!((home.shown(false), home.shown(true)), (vec![personal.1], vec![mine.1, bens.1]));
        assert_eq!(home.store.pending_changes().expect("pending"), 1, "only the trashing");
    }

    #[test]
    fn an_asset_someone_else_brought_moves_into_the_shared_library_for_good() {
        let home = Household::new();
        // As after the user dissolved a shared library as its last member.
        let (mine, bens) = (home.add(false, home.anna), home.add(false, home.ben));
        assert!(!home.move_to(true, &[mine.1, bens.1]).expect("move").reversible);
        assert!(matches!(home.move_to(false, &[bens.1]), Err(Error::Unmovable)));
        assert!(home.move_to(false, &[mine.1]).expect("back").reversible);
    }

    #[test]
    fn without_a_shared_library_there_is_nowhere_to_move() {
        let home = Household::new();
        let (_, key) = home.add(false, home.anna);
        home.sync(&json!({ "tombstones": [{ "kind": "library", "id": home.shared }] }));
        assert!(matches!(home.move_to(true, &[key]), Err(Error::NotMember)));
        assert_eq!(home.store.pending_changes().expect("pending"), 0);
    }

    #[test]
    fn tells_where_assets_are_and_whose() {
        let home = Household::new();
        let ((_, personal), (_, mine), (_, bens)) =
            (home.add(false, home.anna), home.add(true, home.anna), home.add(true, home.ben));
        let tell = |keys: &[i64]| home.store.whereabouts(keys, &home.anna.to_string()).expect("whereabouts");
        assert_eq!(tell(&[]), Whereabouts::default());
        assert_eq!(tell(&[personal]), Whereabouts { personal: true, shared: false, others: false });
        assert_eq!(tell(&[personal, mine]), Whereabouts { personal: true, shared: true, others: false });
        assert_eq!(tell(&[mine, bens]), Whereabouts { personal: false, shared: true, others: true });
    }

    #[test]
    fn a_rejected_move_goes_back_to_where_the_server_has_the_asset() {
        let home = Household::new();
        let (id, key) = home.add(false, home.anna);
        home.move_to(true, &[key]).expect("move");
        home.move_to(false, &[key]).expect("back");
        let (first, _) = home.store.next_change().expect("next").expect("queued");
        home.store.reject(first).expect("reject");
        assert_eq!(home.shown(false), [key]);

        // Another client moved it while the way back was queued.
        home.sync(&json!({ "assets": [home.asset(id, true, home.anna)] }));
        assert_eq!(home.shown(false), [key], "still queued");
        let (second, _) = home.store.next_change().expect("next").expect("queued");
        home.store.reject(second).expect("reject");
        assert_eq!(home.shown(true), [key]);
    }

    #[test]
    fn a_queued_move_stays_on_top_of_what_the_server_sends_until_it_has_it() {
        let home = Household::new();
        let (id, key) = home.add(false, home.anna);
        home.move_to(true, &[key]).expect("move");
        home.sync(&json!({ "assets": [home.asset(id, false, home.anna)] }));
        assert_eq!(home.shown(true), [key]);

        // A sync that began before the server had the move does not take it back.
        let epoch = home.store.begin_refresh();
        home.send();
        home.sync_since(epoch, &json!({ "assets": [home.asset(id, false, home.anna)] }));
        assert_eq!(home.shown(true), [key]);

        // Another client took it back since: the server's word counts, also when a page before the last brought it.
        let epoch = home.store.begin_refresh();
        home.sync_since(epoch, &json!({ "assets": [home.asset(id, false, home.anna)], "hasMore": true }));
        home.sync_since(epoch, &json!({}));
        assert_eq!(home.shown(false), [key]);
    }

    type Turn = fn(Vec<String>) -> Change;
    /// Each state of an asset the user can turn on, by its field and its flag, with the change that does and the one
    /// back.
    const STATES: [(&str, u32, Turn, Turn); 3] = [
        (
            "favourite",
            flags::FAVORITE,
            |ids| Change::Favorite { ids, favorite: true },
            |ids| Change::Favorite { ids, favorite: false },
        ),
        (
            "archived",
            flags::ARCHIVED,
            |ids| Change::Archive { ids, archived: true },
            |ids| Change::Archive { ids, archived: false },
        ),
        ("trashedAt", flags::TRASHED, |ids| Change::Trash { ids }, |ids| Change::Restore { ids }),
    ];

    /// An asset of anna's.
    struct Photo {
        home: Household,
        id: Uuid,
    }

    impl Photo {
        fn new() -> Self {
            let home = Household::new();
            let (id, _) = home.add(false, home.anna);
            Self { home, id }
        }

        /// The asset as the server has it with these fields.
        fn with(&self, fields: &[(&str, bool)]) -> Value {
            let mut asset = self.home.asset(self.id, false, self.home.anna);
            for &(field, on) in fields {
                asset[field] = match field {
                    "trashedAt" => json!(on.then_some("2026-12-21T10:00:00Z")),
                    _ => json!(on),
                };
            }
            asset
        }

        fn sync(&self, fields: &[(&str, bool)]) {
            self.home.sync(&json!({ "assets": [self.with(fields)] }));
        }

        fn change(&self, turn: Turn) {
            self.home.store.enqueue(&[turn(vec![self.id.to_string()])]).expect("change");
        }

        fn is(&self, flag: u32) -> bool {
            let rows = [Scope::Library, Scope::Archive, Scope::Trash]
                .map(|scope| self.home.store.timeline(&scope, LibraryFilter::All, 0).expect("timeline"));
            let [row] = rows.concat()[..] else { panic!("shown once: {rows:?}") };
            row.flags & flag != 0
        }
    }

    #[test]
    fn a_refused_change_shows_what_another_device_did_meanwhile() {
        for (field, flag, on, off) in STATES {
            for (turn, value) in [(on, true), (off, false)] {
                let photo = Photo::new();
                photo.sync(&[(field, !value)]);
                photo.change(turn);
                photo.sync(&[(field, value)]);
                assert_eq!(photo.is(flag), value);
                photo.home.refuse();
                assert_eq!(photo.is(flag), value, "{field} is {value} on the server");

                // Without the other device it goes back.
                photo.sync(&[(field, !value)]);
                photo.change(turn);
                photo.sync(&[(field, !value)]);
                assert_eq!(photo.is(flag), value, "still queued");
                photo.home.refuse();
                assert_eq!(photo.is(flag), !value, "{field} is {} on the server", !value);
            }
        }
    }

    #[test]
    fn a_change_the_server_has_makes_way_for_a_later_one_of_another_device() {
        for (field, flag, on, off) in STATES {
            for (turn, value) in [(on, true), (off, false)] {
                let photo = Photo::new();
                photo.sync(&[(field, !value)]);
                photo.change(turn);

                // A sync that began before the server had it does not take it back.
                let epoch = photo.home.store.begin_refresh();
                photo.home.send();
                photo.home.sync_since(epoch, &json!({ "assets": [photo.with(&[(field, !value)])] }));
                assert_eq!(photo.is(flag), value);

                // The next one brings that another device turned it back, with a page before its last.
                let epoch = photo.home.store.begin_refresh();
                let page = json!({ "assets": [photo.with(&[(field, !value)])], "hasMore": true });
                photo.home.sync_since(epoch, &page);
                photo.home.sync_since(epoch, &json!({}));
                assert_eq!(photo.is(flag), !value, "{field} is {} on the server", !value);
            }
        }
    }

    #[test]
    fn a_queued_change_leaves_the_other_states_to_the_server() {
        for (field, _, on, _) in STATES {
            for (other, flag, _, _) in STATES.into_iter().filter(|(other, ..)| *other != field) {
                let photo = Photo::new();
                photo.change(on);
                photo.sync(&[(other, true)]);
                assert!(photo.is(flag), "{other} beside a queued {field}");
                photo.home.refuse();
                assert!(photo.is(flag), "{other} after a refused {field}");
                photo.change(on);
                photo.sync(&[]);
                assert!(!photo.is(flag), "the other device took {other} back");
            }
        }
    }

    #[test]
    fn a_later_change_stays_on_top_when_an_earlier_one_of_the_same_photo_goes() {
        for (field, flag, on, off) in STATES {
            let photo = Photo::new();
            photo.change(on);
            photo.change(off);
            photo.change(on);
            photo.home.refuse();
            assert!(photo.is(flag), "{field}: the last one still waits");
            photo.home.send();
            photo.sync(&[(field, false)]);
            assert!(photo.is(flag), "{field}: the last one still waits");
            photo.home.refuse();
            assert!(!photo.is(flag), "{field}: the server has it off");
        }
    }

    /// A photo of anna's and an album.
    struct Filed {
        photo: Photo,
        album: Uuid,
    }

    impl Filed {
        fn new(filed: bool) -> Self {
            let (photo, album) = (Photo::new(), Uuid::now_v7());
            photo.home.sync(&json!({
                "albums": [{ "id": album, "name": "Trip", "createdAt": "2026-12-20T10:00:00Z" }],
            }));
            let filed_photo = Self { photo, album };
            if filed {
                filed_photo.sync(true);
            }
            filed_photo
        }

        /// Another device adds the photo to the album or takes it out.
        fn page(&self, filed: bool) -> Value {
            let (album, asset) = (self.album, self.photo.id);
            if filed {
                json!({ "albumAssets": [{ "albumId": album, "assetId": asset, "addedAt": "2026-12-21T10:00:00Z" }] })
            } else {
                json!({ "tombstones": [{ "kind": "albumAsset", "albumId": album, "assetId": asset }] })
            }
        }

        fn sync(&self, filed: bool) {
            self.photo.home.sync(&self.page(filed));
        }

        fn change(&self, filed: bool) {
            let (album, ids) = (self.album.to_string(), vec![self.photo.id.to_string()]);
            let change = if filed { Change::AddToAlbum { album, ids } } else { Change::RemoveFromAlbum { album, ids } };
            self.photo.home.store.enqueue(&[change]).expect("change");
        }

        fn is_filed(&self) -> bool {
            let store = &self.photo.home.store;
            let rows = store.timeline(&Scope::Album(self.album.to_string()), LibraryFilter::All, 0).expect("album");
            let [album] = &store.albums().expect("albums")[..] else { panic!("one album") };
            assert_eq!(usize::try_from(album.count), Ok(rows.len()));
            assert_eq!(album.cover, rows.first().map(|row| row.key));
            !rows.is_empty()
        }
    }

    #[test]
    fn a_refused_album_change_shows_what_another_device_did_meanwhile() {
        for filed in [true, false] {
            let album = Filed::new(!filed);
            album.change(filed);
            assert_eq!(album.is_filed(), filed);
            album.sync(filed);
            album.photo.home.refuse();
            assert_eq!(album.is_filed(), filed, "the other device did the same");

            // The user turns it back, and so does the other device, before it changes its mind.
            album.change(!filed);
            album.sync(!filed);
            album.sync(filed);
            assert_eq!(album.is_filed(), !filed, "still queued");
            album.photo.home.refuse();
            assert_eq!(album.is_filed(), filed, "as the server has it");
        }
    }

    #[test]
    fn an_album_change_the_server_has_makes_way_for_a_later_one_of_another_device() {
        for filed in [true, false] {
            let album = Filed::new(!filed);
            album.change(filed);

            // A sync that began before the server had it does not take it back, even one from the start.
            let home = &album.photo.home;
            home.store.begin_resync().expect("resync");
            let epoch = home.store.begin_refresh();
            home.send();
            let mut page = json!({
                "libraries": [{ "id": home.personal, "kind": "personal", "name": null, "members": [] }],
                "assets": [album.photo.with(&[])],
                "albums": [{ "id": album.album, "name": "Trip", "createdAt": "2026-12-20T10:00:00Z" }],
            });
            if !filed {
                page["albumAssets"] = album.page(true)["albumAssets"].clone();
            }
            home.sync_since(epoch, &page);
            assert_eq!(album.is_filed(), filed);

            // The next one brings what the server has, and that another device turned it back.
            let epoch = home.store.begin_refresh();
            let mut page = album.page(!filed);
            page["hasMore"] = json!(true);
            home.sync_since(epoch, &page);
            home.sync_since(epoch, &json!({}));
            assert_eq!(album.is_filed(), !filed);
        }
    }

    #[test]
    fn a_later_album_change_stays_on_top_when_an_earlier_one_goes() {
        let album = Filed::new(false);
        album.change(true);
        album.change(false);
        album.change(true);
        album.photo.home.refuse();
        assert!(album.is_filed(), "the last one still waits");
        album.photo.home.send();
        album.sync(false);
        assert!(album.is_filed(), "the last one still waits");
        album.photo.home.refuse();
        assert!(!album.is_filed(), "the server has it out");
    }

    #[test]
    fn a_refused_deletion_brings_back_what_the_server_has_now() {
        let photo = Photo::new();
        let key = photo.home.key(photo.id);
        photo.change(|ids| Change::Favorite { ids, favorite: true });
        photo.change(|ids| Change::Delete { ids });
        // It had the highest key, which the next asset gets.
        let (_, other) = photo.home.add(false, photo.home.anna);
        assert_eq!(other, key);
        photo.sync(&[("archived", true)]);
        assert_eq!(photo.home.shown(false), [other], "still queued");

        photo.home.refuse();
        photo.home.refuse();
        let rows = photo.home.store.timeline(&Scope::Archive, LibraryFilter::All, 0).expect("archive");
        assert_eq!(rows.iter().map(|row| row.flags & flags::FAVORITE).collect::<Vec<_>>(), [0]);
        assert_eq!(photo.home.id(rows[0].key), photo.id);
        assert_eq!(photo.home.shown(false), [other]);
    }

    #[test]
    fn a_refused_deletion_keeps_the_key_through_what_the_server_sends() {
        let photo = Photo::new();
        let key = photo.home.key(photo.id);
        photo.home.add(false, photo.home.anna);
        photo.change(|ids| Change::Delete { ids });
        photo.sync(&[("favourite", true)]);
        photo.home.refuse();
        let rows = photo.home.store.timeline(&Scope::Favorites, LibraryFilter::All, 0).expect("favourites");
        assert_eq!(rows.iter().map(|row| row.key).collect::<Vec<_>>(), [key]);
    }

    #[test]
    fn a_refused_deletion_leaves_out_what_is_gone_on_the_server() {
        type Goes = fn(&Household, Uuid);
        let ways: [(bool, Goes); 3] = [
            (false, |home, id| home.sync(&json!({ "tombstones": [{ "kind": "asset", "id": id }] }))),
            (true, |home, _| home.sync(&json!({ "tombstones": [{ "kind": "library", "id": home.shared }] }))),
            (false, |home, _| {
                home.store.begin_resync().expect("resync");
                home.sync(&json!({}));
            }),
        ];
        for (shared, goes) in ways {
            let home = Household::new();
            let ((gone, _), (_, stays)) = (home.add(shared, home.anna), home.add(false, home.anna));
            let ids = home.store.asset_ids(&[home.key(gone), stays]).expect("ids");
            home.store.enqueue(&[Change::Delete { ids: ids.clone() }]).expect("delete");
            goes(&home, gone);
            home.refuse();
            let back = home.store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline");
            let back: Vec<String> =
                back.iter().map(|row| home.store.asset_id(row.key).expect("id").expect("known")).collect();
            assert!(!back.contains(&ids[0]), "{back:?}");
        }
    }

    #[test]
    fn the_library_goes_with_what_the_server_has_in_it() {
        let home = Household::new();
        let ((_, coming), (_, leaving), (_, staying)) =
            (home.add(false, home.anna), home.add(true, home.anna), home.add(true, home.ben));
        home.move_to(true, &[coming]).expect("into it");
        home.move_to(false, &[leaving]).expect("out of it");
        assert_eq!(home.shown(true), [coming, staying]);

        home.sync(&json!({ "tombstones": [{ "kind": "library", "id": home.shared }] }));

        assert_eq!(home.shown(false), [coming], "the server never had it anywhere else");
        assert_eq!(home.shown(true), Vec::<i64>::new());
        assert_eq!(home.store.timeline(&Scope::Library, LibraryFilter::All, 0).expect("timeline").len(), 1);
    }

    #[test]
    fn a_resync_without_the_library_shows_queued_moves_where_they_were() {
        let home = Household::new();
        let (id, key) = home.add(false, home.anna);
        home.move_to(true, &[key]).expect("move");
        home.store.begin_resync().expect("resync");
        let personal = json!({ "id": home.personal, "kind": "personal", "name": null, "members": [] });
        home.sync(&json!({ "libraries": [personal], "assets": [home.asset(id, false, home.anna)] }));
        assert_eq!(home.shown(false), [key]);
        assert!(!home.store.has_shared_library().expect("libraries"));
    }
}
