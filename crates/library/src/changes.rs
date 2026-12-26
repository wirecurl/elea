//! Changes the user makes. Each one is applied to the store at once and waits in a queue until the
//! server has it; when the server rejects it, its effect on the store is undone.

use elea_editing::Settings;
use elea_immich::{AssetChanges, Client, Visibility};
use elea_protocol::{
    AlbumAssets, AlbumChangeUndo, AlbumCover, AlbumName, AlbumSelection, ArchiveChange, AssetMove, AssetSelection,
    CaptionChange, Command, CommandRequest, ContentChange, FavouriteChange, LibraryKind, PhotoContent, StackKeyChange,
};
use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{CachedStatement, OptionalExtension, ToSql, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Error, ErrorKind};
use crate::store::{Collection, NOT_SYNCED, show_content};

mod edits;
mod frames;
mod people;
mod pins;

pub(crate) use edits::{EditChange, EditRequest, EditUndo, EditedPhoto};
pub(crate) use frames::{FACE_COLUMNS, read_place};
pub(crate) use people::{Answered, Faces, PeopleChange};
pub(crate) use pins::{ListedPin, PinChange};

/// One change to the library, naming assets by their server id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Change {
    Favorite {
        ids: Vec<String>,
        favorite: bool,
    },
    Archive {
        ids: Vec<String>,
        archived: bool,
    },
    Trash {
        ids: Vec<String>,
    },
    Restore {
        ids: Vec<String>,
    },
    /// Deletes for good, trashed or not; only for an action the user confirmed.
    Delete {
        ids: Vec<String>,
    },
    /// Makes an album under an id from here, so that it can be filled before the server knows it.
    CreateAlbum {
        album: String,
        name: String,
    },
    RenameAlbum {
        album: String,
        name: String,
    },
    /// What is in the album stays in the library.
    DeleteAlbum {
        album: String,
    },
    AddToAlbum {
        album: String,
        ids: Vec<String>,
    },
    RemoveFromAlbum {
        album: String,
        ids: Vec<String>,
    },
    /// Takes back what the change sent as `command` did to an album: these assets came into it, or went.
    UndoInAlbum(AlbumUndo),
    /// Has the album shown by this asset, or by the one the server picks.
    AlbumCover {
        album: String,
        id: Option<String>,
    },
    Describe {
        id: String,
        description: String,
    },
    /// Into the shared library, or back into the user's personal one.
    Move {
        ids: Vec<String>,
        shared: bool,
    },
    /// Shows the stack of the asset as the asset, for everyone who sees the library.
    KeyPhoto {
        id: String,
    },
    /// Says that photos show something, or that they do not.
    Content {
        ids: Vec<String>,
        content: PhotoContent,
        belongs: bool,
    },
    People(PeopleChange),
    Edit(EditChange),
    Pin(PinChange),
}

/// What a change of an album did, so it can be taken back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AlbumUndo {
    pub command: Uuid,
    pub album: String,
    pub added: bool,
    pub ids: Vec<String>,
}

impl AlbumUndo {
    pub fn change(self) -> Change {
        let Self { album, added, ids, .. } = self;
        if added { Change::AddToAlbum { album, ids } } else { Change::RemoveFromAlbum { album, ids } }
    }

    /// The change that does the opposite.
    pub fn opposite(self) -> Change {
        Self { added: !self.added, ..self }.change()
    }
}

/// What a change asks an Elea server for.
#[derive(Debug)]
pub(crate) enum Request {
    Command(CommandRequest),
    /// A command as JSON, for an edit that may hold what the types do not know.
    Edit(serde_json::Value),
    /// No command: what is in the library already stays, so sending it twice does no harm.
    Move(AssetMove),
}

/// The assets a change removed, as they were: what the store keeps nowhere else, so the change can be undone.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Undo {
    removed: Vec<StoredAsset>,
}

impl Undo {
    /// Whether the change removed assets.
    pub fn is_deletion(&self) -> bool {
        !self.removed.is_empty()
    }

    /// Takes over what a later sync brought back of the removed assets, or brought at all, and the change removed again.
    /// They keep the keys they had first.
    pub fn renew(&mut self, again: Self) {
        for mut asset in again.removed {
            match self.removed.iter_mut().find(|known| known.id == asset.id) {
                Some(known) => {
                    asset.key = known.key;
                    *known = asset;
                }
                None => self.removed.push(asset),
            }
        }
    }

    /// Forgets the removed assets that are gone on the server, by their id and the library it had them in, and says
    /// whether there were any.
    pub fn forget(
        &mut self,
        mut is_gone: impl FnMut(&str, Option<&str>) -> rusqlite::Result<bool>,
    ) -> rusqlite::Result<bool> {
        let before = self.removed.len();
        for asset in std::mem::take(&mut self.removed) {
            if !is_gone(&asset.id, asset.server_library_id.as_deref())? {
                self.removed.push(asset);
            }
        }
        Ok(self.removed.len() < before)
    }

    /// Puts the removed assets back.
    pub fn restore(&self, transaction: &Transaction<'_>) -> rusqlite::Result<()> {
        // An asset that came meanwhile may have been given the key.
        let mut insert = transaction.prepare_cached(&format!(
            "INSERT OR IGNORE INTO assets ({ASSET_COLUMNS})
             VALUES ((SELECT ?1 WHERE NOT EXISTS (SELECT 1 FROM assets WHERE key = ?1)), ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28,
                ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45, ?46,
                ?47, ?48, ?49, ?50)"
        ))?;
        for row in &self.removed {
            insert.execute(params![
                row.key,
                row.id,
                row.owner_id,
                row.taken_at,
                row.utc_offset,
                row.uploaded_at,
                row.ratio,
                row.thumbhash,
                row.color,
                row.is_video,
                row.duration_ms,
                row.is_favorite,
                row.visibility,
                row.is_trashed,
                row.live_video_id,
                row.city,
                row.country,
                row.latitude,
                row.longitude,
                row.library_id,
                row.stack_id,
                row.primary_resource_id,
                // Queued before the store knew the difference.
                row.server_library_id.as_ref().or(row.library_id.as_ref()),
                row.is_dated,
                row.taken_nanos,
                row.server_is_favorite.unwrap_or(row.is_favorite),
                row.server_visibility.as_ref().unwrap_or(&row.visibility),
                row.server_is_trashed.unwrap_or(row.is_trashed),
                row.geometry_id,
                row.server_ratio.unwrap_or(row.ratio),
                row.edit.as_ref().map(Json),
                row.server_edit.as_ref().map(Json),
                row.drawn_edit.as_ref().map(Json),
                row.rendering_id,
                row.edit_state,
                row.file_width,
                row.file_height,
                row.file_thumbhash,
                row.made,
                row.file_id,
                row.untouched_id,
                row.untouched_type,
                row.region,
                row.city_de,
                row.region_de,
                row.traits,
                row.own_edit_at,
                row.server_own_edit_at,
                // Queued before anybody could correct them.
                row.server_traits.or(row.traits),
                row.place_id,
            ])?;
        }
        Ok(())
    }
}

/// A row of the assets table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of the asset")]
struct StoredAsset {
    key: i64,
    id: String,
    owner_id: String,
    taken_at: i64,
    utc_offset: i64,
    uploaded_at: i64,
    ratio: f64,
    thumbhash: Option<String>,
    color: i64,
    is_video: bool,
    duration_ms: Option<i64>,
    is_favorite: bool,
    visibility: String,
    is_trashed: bool,
    live_video_id: Option<String>,
    city: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    #[serde(default)]
    library_id: Option<String>,
    #[serde(default)]
    stack_id: Option<String>,
    #[serde(default)]
    primary_resource_id: Option<String>,
    #[serde(default)]
    server_library_id: Option<String>,
    /// What an earlier version queued is taken as dated, until a sync tells.
    #[serde(default = "dated")]
    is_dated: bool,
    /// As for `is_dated`: none until a sync tells.
    #[serde(default)]
    taken_nanos: i64,
    /// What an earlier version queued did not tell apart from what is shown.
    #[serde(default)]
    server_is_favorite: Option<bool>,
    #[serde(default)]
    server_visibility: Option<String>,
    #[serde(default)]
    server_is_trashed: Option<bool>,
    #[serde(default)]
    geometry_id: Option<String>,
    /// What an earlier version queued showed no edit, until a sync tells.
    #[serde(default)]
    server_ratio: Option<f64>,
    #[serde(default)]
    edit: Option<Settings>,
    #[serde(default)]
    server_edit: Option<Settings>,
    #[serde(default)]
    drawn_edit: Option<Settings>,
    #[serde(default)]
    rendering_id: Option<String>,
    #[serde(default)]
    edit_state: Option<String>,
    #[serde(default)]
    file_width: Option<u32>,
    #[serde(default)]
    file_height: Option<u32>,
    #[serde(default)]
    file_thumbhash: Option<String>,
    #[serde(default)]
    made: u32,
    #[serde(default)]
    file_id: Option<String>,
    #[serde(default)]
    untouched_id: Option<String>,
    #[serde(default)]
    untouched_type: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    city_de: Option<String>,
    #[serde(default)]
    region_de: Option<String>,
    /// What an earlier version queued is untold, until a sync tells.
    #[serde(default)]
    traits: Option<u32>,
    #[serde(default)]
    own_edit_at: Option<i64>,
    #[serde(default)]
    server_own_edit_at: Option<i64>,
    #[serde(default)]
    server_traits: Option<u32>,
    #[serde(default)]
    place_id: Option<u32>,
}

fn dated() -> bool {
    true
}

const ASSET_COLUMNS: &str = "key, id, owner_id, taken_at, utc_offset, uploaded_at, ratio, thumbhash, color, is_video,
    duration_ms, is_favorite, visibility, is_trashed, live_video_id, city, country, latitude, longitude, library_id,
    stack_id, primary_resource_id, server_library_id, is_dated, taken_nanos, server_is_favorite, server_visibility,
    server_is_trashed, geometry_id, server_ratio, edit, server_edit, drawn_edit, rendering_id, edit_state, file_width,
    file_height, file_thumbhash, made, file_id, untouched_id, untouched_type, region, city_de, region_de,
    traits, own_edit_at, server_own_edit_at, server_traits, place_id";

impl Change {
    /// Whether the change names no asset, so there is nothing to do.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Favorite { ids, .. }
            | Self::Archive { ids, .. }
            | Self::Trash { ids }
            | Self::Restore { ids }
            | Self::Delete { ids }
            | Self::AddToAlbum { ids, .. }
            | Self::RemoveFromAlbum { ids, .. }
            | Self::Move { ids, .. }
            | Self::Content { ids, .. } => ids.is_empty(),
            Self::CreateAlbum { .. }
            | Self::RenameAlbum { .. }
            | Self::DeleteAlbum { .. }
            | Self::UndoInAlbum(_)
            | Self::AlbumCover { .. }
            | Self::Describe { .. }
            | Self::KeyPhoto { .. }
            | Self::People(_)
            | Self::Edit(_)
            | Self::Pin(_) => false,
        }
    }

    /// The album the change is about.
    pub fn album(&self) -> Option<&str> {
        match self {
            Self::CreateAlbum { album, .. }
            | Self::RenameAlbum { album, .. }
            | Self::DeleteAlbum { album }
            | Self::AddToAlbum { album, .. }
            | Self::RemoveFromAlbum { album, .. }
            | Self::UndoInAlbum(AlbumUndo { album, .. })
            | Self::AlbumCover { album, .. } => Some(album),
            _ => None,
        }
    }

    /// The change for the others when `gone` names some of its assets. `None` when it names none or all of them, and for
    /// what is about a single asset, an album as such, a person, a pin or an undo.
    pub fn without(&self, gone: &[Uuid]) -> Option<Self> {
        let mut change = self.clone();
        let (named, left) = change.leave_out(gone)?;
        (0 < left && left < named).then_some(change)
    }

    /// Why the server did not take the change.
    pub fn failure(&self, error: &Error) -> ErrorKind {
        match (self, error.kind()) {
            (Self::Edit(_), ErrorKind::PictureChanged) => ErrorKind::EditOutdated,
            (_, kind) => kind,
        }
    }

    /// Whether `gone` names all the assets of a change that would go to the others without them.
    pub fn is_empty_without(&self, gone: &[Uuid]) -> bool {
        self.clone().leave_out(gone).is_some_and(|(named, left)| 0 < named && left == 0)
    }

    /// Takes the assets in `gone` out, and says how many the change named before and names now. `None` when it cannot do
    /// without any.
    fn leave_out(&mut self, gone: &[Uuid]) -> Option<(usize, usize)> {
        let is_left = |id: &str| !Uuid::parse_str(id).is_ok_and(|id| gone.contains(&id));
        match self {
            Self::Favorite { ids, .. }
            | Self::Archive { ids, .. }
            | Self::Trash { ids }
            | Self::Restore { ids }
            | Self::Delete { ids }
            | Self::AddToAlbum { ids, .. }
            | Self::RemoveFromAlbum { ids, .. }
            | Self::Move { ids, .. }
            | Self::Content { ids, .. } => {
                let named = ids.len();
                ids.retain(|id| is_left(id));
                Some((named, ids.len()))
            }
            Self::Edit(EditChange { request, photos }) if !matches!(request, EditRequest::Undo { .. }) => {
                let named = photos.len();
                photos.retain(|photo| is_left(&photo.id));
                Some((named, photos.len()))
            }
            Self::CreateAlbum { .. }
            | Self::RenameAlbum { .. }
            | Self::DeleteAlbum { .. }
            | Self::UndoInAlbum(_)
            | Self::AlbumCover { .. }
            | Self::Describe { .. }
            | Self::KeyPhoto { .. }
            | Self::People(_)
            | Self::Edit(_)
            | Self::Pin(_) => None,
        }
    }

    /// Whether the change is to take assets away, so it is as good as done for those that are gone.
    pub fn removes(&self) -> bool {
        matches!(self, Self::Trash { .. } | Self::Delete { .. })
    }

    /// The change in parts naming at most `most` assets each, in order.
    pub fn split(self, most: usize) -> Vec<Self> {
        let parts = |ids: Vec<String>, make: &dyn Fn(Vec<String>) -> Self| -> Vec<Self> {
            if ids.len() <= most {
                return vec![make(ids)];
            }
            ids.chunks(most).map(|part| make(part.to_vec())).collect()
        };
        match self {
            Self::Favorite { ids, favorite } => parts(ids, &|ids| Self::Favorite { ids, favorite }),
            Self::Archive { ids, archived } => parts(ids, &|ids| Self::Archive { ids, archived }),
            Self::Trash { ids } => parts(ids, &|ids| Self::Trash { ids }),
            Self::Restore { ids } => parts(ids, &|ids| Self::Restore { ids }),
            Self::Delete { ids } => parts(ids, &|ids| Self::Delete { ids }),
            Self::AddToAlbum { album, ids } => parts(ids, &|ids| Self::AddToAlbum { album: album.clone(), ids }),
            Self::RemoveFromAlbum { album, ids } => {
                parts(ids, &|ids| Self::RemoveFromAlbum { album: album.clone(), ids })
            }
            Self::Move { ids, shared } => parts(ids, &|ids| Self::Move { ids, shared }),
            Self::Content { ids, content, belongs } => parts(ids, &|ids| Self::Content { ids, content, belongs }),
            Self::People(change) => change.split(most).into_iter().map(Self::People).collect(),
            single @ (Self::CreateAlbum { .. }
            | Self::RenameAlbum { .. }
            | Self::DeleteAlbum { .. }
            | Self::UndoInAlbum(_)
            | Self::AlbumCover { .. }
            | Self::Describe { .. }
            | Self::KeyPhoto { .. }
            | Self::Edit(_)
            | Self::Pin(_)) => vec![single],
        }
    }

    /// What to send an Elea server for the change, a command under the given id; `None` when it names something that is
    /// no Elea id, which no Elea server can know. `editing` is what this one said last of [`ServerInfo::editing`].
    ///
    /// [`ServerInfo::editing`]: elea_protocol::ServerInfo::editing
    pub fn request(&self, id: Uuid, editing: u32) -> Option<Request> {
        let assets = |ids: &[String]| ids.iter().map(|id| Uuid::parse_str(id).ok()).collect::<Option<Vec<_>>>();
        let command = match self {
            Self::Favorite { ids, favorite } => {
                Command::SetFavourite(FavouriteChange { asset_ids: assets(ids)?, favourite: *favorite })
            }
            Self::Archive { ids, archived } => {
                Command::SetArchived(ArchiveChange { asset_ids: assets(ids)?, archived: *archived })
            }
            Self::Trash { ids } => Command::Trash(AssetSelection { asset_ids: assets(ids)? }),
            Self::Restore { ids } => Command::Restore(AssetSelection { asset_ids: assets(ids)? }),
            Self::Delete { ids } => Command::DeletePermanently(AssetSelection { asset_ids: assets(ids)? }),
            Self::CreateAlbum { album, name } => {
                Command::CreateAlbum(AlbumName { album_id: Uuid::parse_str(album).ok()?, name: name.clone() })
            }
            Self::RenameAlbum { album, name } => {
                Command::RenameAlbum(AlbumName { album_id: Uuid::parse_str(album).ok()?, name: name.clone() })
            }
            Self::DeleteAlbum { album } => {
                Command::DeleteAlbum(AlbumSelection { album_id: Uuid::parse_str(album).ok()? })
            }
            Self::AddToAlbum { album, ids } => {
                Command::AddToAlbum(AlbumAssets { album_id: Uuid::parse_str(album).ok()?, asset_ids: assets(ids)? })
            }
            Self::RemoveFromAlbum { album, ids } => Command::RemoveFromAlbum(AlbumAssets {
                album_id: Uuid::parse_str(album).ok()?,
                asset_ids: assets(ids)?,
            }),
            Self::UndoInAlbum(undo) => Command::UndoAlbumChange(AlbumChangeUndo { command_id: undo.command }),
            Self::AlbumCover { album, id } => Command::SetAlbumCover(AlbumCover {
                album_id: Uuid::parse_str(album).ok()?,
                asset_id: match id {
                    Some(id) => Some(Uuid::parse_str(id).ok()?),
                    None => None,
                },
            }),
            Self::Describe { id, description } => Command::SetCaption(CaptionChange {
                asset_id: Uuid::parse_str(id).ok()?,
                caption: Some(description.trim()).filter(|text| !text.is_empty()).map(str::to_owned),
            }),
            Self::Move { ids, shared } => {
                let target = if *shared { LibraryKind::Shared } else { LibraryKind::Personal };
                return Some(Request::Move(AssetMove { asset_ids: assets(ids)?, target }));
            }
            Self::KeyPhoto { id } => Command::SetStackKey(StackKeyChange { asset_id: Uuid::parse_str(id).ok()? }),
            Self::Content { ids, content, belongs } => {
                Command::SetContent(ContentChange { asset_ids: assets(ids)?, content: *content, belongs: *belongs })
            }
            Self::People(change) => change.command()?,
            Self::Edit(change) => return change.request(id, editing),
            Self::Pin(change) => change.command(),
        };
        Some(Request::Command(CommandRequest { id, command }))
    }

    /// Sends the change to an Immich server.
    pub async fn send(&self, client: &Client) -> Result<(), Error> {
        let sent = match self {
            Self::Favorite { ids, favorite } => {
                client
                    .update_assets(ids, &AssetChanges { is_favorite: Some(*favorite), ..AssetChanges::default() })
                    .await
            }
            Self::Archive { ids, archived } => {
                let visibility = if *archived { Visibility::Archive } else { Visibility::Timeline };
                client
                    .update_assets(ids, &AssetChanges { visibility: Some(visibility), ..AssetChanges::default() })
                    .await
            }
            Self::Trash { ids } => client.trash_assets(ids).await,
            Self::Restore { ids } => client.restore_assets(ids).await,
            Self::Delete { ids } => client.delete_assets_permanently(ids).await,
            Self::AddToAlbum { album, ids } => client.add_to_album(album, ids).await,
            Self::RemoveFromAlbum { album, ids } => client.remove_from_album(album, ids).await,
            Self::Describe { id, description } => {
                let changes = AssetChanges { description: Some(description.clone()), ..AssetChanges::default() };
                client.update_assets(std::slice::from_ref(id), &changes).await
            }
            // Immich has one library per user, and neither its stacks nor its faces are synced. Nor are its edits, and
            // it does not tell what a photo shows or know pins.
            Self::CreateAlbum { .. }
            | Self::RenameAlbum { .. }
            | Self::DeleteAlbum { .. }
            | Self::UndoInAlbum(_)
            | Self::AlbumCover { .. }
            | Self::Move { .. }
            | Self::KeyPhoto { .. }
            | Self::Content { .. }
            | Self::People(_)
            | Self::Edit(_)
            | Self::Pin(_) => return Err(Error::Unsupported),
        };
        Ok(sent?)
    }

    /// Applies the change to what the store shows and returns what it removed. Applying it again changes nothing more.
    pub fn apply(&self, transaction: &Transaction<'_>) -> rusqlite::Result<Undo> {
        let mut undo = Undo::default();
        match self {
            Self::Favorite { ids, favorite } => {
                let sql = "UPDATE assets SET is_favorite = ?2 WHERE id = ?1 AND is_favorite != ?2";
                each(transaction, sql, ids, |run, id| run.execute(params![id, favorite]))?;
            }
            Self::Archive { ids, archived } => {
                let (from, to) = visibilities(*archived);
                let sql = "UPDATE assets SET visibility = ?3 WHERE id = ?1 AND visibility = ?2";
                each(transaction, sql, ids, |run, id| run.execute(params![id, from, to]))?;
            }
            Self::Trash { ids } => {
                let sql = "UPDATE assets SET is_trashed = 1 WHERE id = ?1 AND is_trashed = 0";
                each(transaction, sql, ids, |run, id| run.execute([id]))?;
            }
            Self::Restore { ids } => {
                let sql = "UPDATE assets SET is_trashed = 0 WHERE id = ?1 AND is_trashed = 1";
                each(transaction, sql, ids, |run, id| run.execute([id]))?;
            }
            Self::Delete { ids } => {
                let mut select =
                    transaction.prepare_cached(&format!("SELECT {ASSET_COLUMNS} FROM assets WHERE id = ?1"))?;
                let mut delete = transaction.prepare_cached("DELETE FROM assets WHERE id = ?1")?;
                for id in ids {
                    if let Some(row) = select.query_row([id], read_asset).optional()? {
                        delete.execute([id])?;
                        undo.removed.push(row);
                    }
                }
            }
            Self::AddToAlbum { album, ids } => {
                let collection = Collection::Album(album).key();
                let sql = "UPDATE online_entries SET is_shown = 1 WHERE asset_id = ?1 AND album_id = ?2";
                each(transaction, sql, ids, |run, id| run.execute([id, album]))?;
                // What an album the sync leaves out holds already is among its entries.
                let sql = format!(
                    "INSERT INTO members (asset_id, collection, on_server)
                     SELECT id, ?2, 0 FROM assets WHERE id = ?1 AND NOT EXISTS (
                        SELECT 1 FROM online_entries o JOIN online_albums l ON l.id = o.album_id
                        WHERE o.asset_id = ?1 AND o.album_id = ?3 AND o.is_listed = 1 AND {NOT_SYNCED})
                     ON CONFLICT (collection, asset_id) DO UPDATE SET is_shown = 1"
                );
                each(transaction, &sql, ids, |run, id| run.execute([id, &collection, album]))?;
            }
            Self::UndoInAlbum(undo) => {
                undo.clone().opposite().apply(transaction)?;
            }
            Self::RemoveFromAlbum { album, ids } => {
                let collection = Collection::Album(album).key();
                let sql = "UPDATE members SET is_shown = 0 WHERE asset_id = ?1 AND collection = ?2";
                each(transaction, sql, ids, |run, id| run.execute([id, &collection]))?;
                let sql = "UPDATE online_entries SET is_shown = 0 WHERE asset_id = ?1 AND album_id = ?2";
                each(transaction, sql, ids, |run, id| run.execute([id, album]))?;
            }
            // The description lives on the server; details show the pending one meanwhile, and the lists of albums and
            // pins what is on its way.
            Self::Describe { .. }
            | Self::CreateAlbum { .. }
            | Self::RenameAlbum { .. }
            | Self::DeleteAlbum { .. }
            | Self::AlbumCover { .. }
            | Self::Pin(_) => {}
            Self::Move { ids, shared } => {
                let kind = if *shared { "shared" } else { "personal" };
                let library: Option<String> = transaction
                    .prepare_cached("SELECT id FROM libraries WHERE kind = ?1")?
                    .query_row([kind], |row| row.get(0))
                    .optional()?;
                // Without the library the assets show where the server has them.
                if let Some(library) = library {
                    let sql = "UPDATE assets SET library_id = ?2 WHERE id = ?1 AND library_id != ?2";
                    each(transaction, sql, ids, |run, id| run.execute([id, &library]))?;
                    // Who its faces are stays with the people of the library it leaves, and is back when it is.
                    let sql = "UPDATE faces SET person_id = NULL
                        WHERE asset_id = ?1 AND person_id IN (SELECT id FROM people WHERE library_id != ?2)";
                    each(transaction, sql, ids, |run, id| run.execute([id, &library]))?;
                    let sql = "UPDATE faces SET person_id = server_person_id
                        WHERE asset_id = ?1 AND person_id IS NULL
                            AND server_person_id IN (SELECT id FROM people WHERE library_id = ?2)";
                    each(transaction, sql, ids, |run, id| run.execute([id, &library]))?;
                }
            }
            Self::KeyPhoto { id } => {
                let sql = "UPDATE stacks SET key_asset_id = ?1
                    WHERE id = (SELECT stack_id FROM assets WHERE id = ?1) AND key_asset_id != ?1";
                transaction.prepare_cached(sql)?.execute([id])?;
            }
            Self::Content { ids, content, belongs } => show_content(transaction, ids, *content, *belongs)?,
            Self::People(change) => change.apply(transaction)?,
            Self::Edit(change) => change.apply(transaction)?,
        }
        Ok(undo)
    }

    /// Notes that the server has the change, where the store keeps what the server has and the refresh that lets go of
    /// the change may not bring it: which assets an album holds.
    pub fn settle(&self, transaction: &Transaction<'_>) -> rusqlite::Result<()> {
        if let Self::UndoInAlbum(undo) = self {
            undo.clone().opposite().settle(transaction)?;
            if undo.added {
                return Ok(());
            }
            // What only the album shows the user is among its entries alone.
            let sql = "UPDATE online_entries SET is_listed = 1 WHERE asset_id = ?1 AND album_id = ?2";
            return each(transaction, sql, &undo.ids, |run, id| run.execute([id, &undo.album]));
        }
        if let Self::AlbumCover { album, id } = self {
            transaction
                .prepare_cached(
                    "UPDATE online_albums SET cover_asset_id = ?2, is_cover_chosen = ?2 IS NOT NULL,
                        is_cover_in_library = EXISTS (SELECT 1 FROM assets WHERE id = ?2),
                        cover_thumbhash = (SELECT thumbhash FROM online_entries WHERE album_id = ?1 AND asset_id = ?2)
                     WHERE id = ?1",
                )?
                .execute(params![album, id])?;
            return Ok(());
        }
        let (Self::AddToAlbum { album, ids } | Self::RemoveFromAlbum { album, ids }) = self else { return Ok(()) };
        let (collection, holds) = (Collection::Album(album).key(), matches!(self, Self::AddToAlbum { .. }));
        let sql = "UPDATE members SET on_server = ?3 WHERE asset_id = ?1 AND collection = ?2";
        each(transaction, sql, ids, |run, id| run.execute(params![id, collection, holds]))?;
        if holds {
            let sql = format!(
                "INSERT INTO online_entries (asset_id, album_id, is_listed, in_library, can_remove, can_save, color)
                 SELECT ?1, l.id, 1, 1, 1, 1, 0 FROM online_albums l WHERE l.id = ?2 AND {NOT_SYNCED}
                 ON CONFLICT (album_id, asset_id) DO UPDATE SET is_listed = 1"
            );
            each(transaction, &sql, ids, |run, id| run.execute([id, album]))?;
            // No sync would ever take them out of such an album again.
            let sql = format!(
                "DELETE FROM members WHERE asset_id = ?1 AND collection = ?2
                    AND EXISTS (SELECT 1 FROM online_albums l WHERE l.id = ?3 AND {NOT_SYNCED})"
            );
            each(transaction, &sql, ids, |run, id| run.execute([id, &collection, album]))
        } else {
            let sql =
                "UPDATE online_entries SET is_listed = 0, added_place = NULL WHERE asset_id = ?1 AND album_id = ?2";
            each(transaction, sql, ids, |run, id| run.execute([id, album]))
        }
    }
}

/// The visibility an archive change moves assets from and to.
fn visibilities(archived: bool) -> (&'static str, &'static str) {
    if archived { ("timeline", "archive") } else { ("archive", "timeline") }
}

/// Prepares `sql` once and runs it for each id.
fn each(
    transaction: &Transaction<'_>,
    sql: &str,
    ids: &[String],
    run: impl Fn(&mut CachedStatement<'_>, &str) -> rusqlite::Result<usize>,
) -> rusqlite::Result<()> {
    let mut statement = transaction.prepare_cached(sql)?;
    for id in ids {
        run(&mut statement, id)?;
    }
    Ok(())
}

fn read_asset(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredAsset> {
    Ok(StoredAsset {
        key: row.get(0)?,
        id: row.get(1)?,
        owner_id: row.get(2)?,
        taken_at: row.get(3)?,
        utc_offset: row.get(4)?,
        uploaded_at: row.get(5)?,
        ratio: row.get(6)?,
        thumbhash: row.get(7)?,
        color: row.get(8)?,
        is_video: row.get(9)?,
        duration_ms: row.get(10)?,
        is_favorite: row.get(11)?,
        visibility: row.get(12)?,
        is_trashed: row.get(13)?,
        live_video_id: row.get(14)?,
        city: row.get(15)?,
        country: row.get(16)?,
        latitude: row.get(17)?,
        longitude: row.get(18)?,
        library_id: row.get(19)?,
        stack_id: row.get(20)?,
        primary_resource_id: row.get(21)?,
        server_library_id: row.get(22)?,
        is_dated: row.get(23)?,
        taken_nanos: row.get(24)?,
        server_is_favorite: row.get(25)?,
        server_visibility: row.get(26)?,
        server_is_trashed: row.get(27)?,
        geometry_id: row.get(28)?,
        server_ratio: row.get(29)?,
        edit: read_edit(row, 30)?,
        server_edit: read_edit(row, 31)?,
        drawn_edit: read_edit(row, 32)?,
        rendering_id: row.get(33)?,
        edit_state: row.get(34)?,
        file_width: row.get(35)?,
        file_height: row.get(36)?,
        file_thumbhash: row.get(37)?,
        made: row.get(38)?,
        file_id: row.get(39)?,
        untouched_id: row.get(40)?,
        untouched_type: row.get(41)?,
        region: row.get(42)?,
        city_de: row.get(43)?,
        region_de: row.get(44)?,
        traits: row.get(45)?,
        own_edit_at: row.get(46)?,
        server_own_edit_at: row.get(47)?,
        server_traits: row.get(48)?,
        place_id: row.get(49)?,
    })
}

/// Changes, their undo data and the settings of edits are kept as JSON.
pub(crate) fn to_json(value: &impl Serialize, out: Assign<'_>) -> rusqlite::Result<()> {
    let json =
        serde_json::to_string(value).map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    out.assign_transient_text(json)
}

pub(crate) fn from_json<T: for<'de> Deserialize<'de>>(value: ValueRef<'_>) -> FromSqlResult<T> {
    serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
}

/// An edit from a column that holds [`Json`]; none where the file shows as it is.
pub(crate) fn read_edit(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Option<Settings>> {
    Ok(row.get::<_, Option<Json<_>>>(column)?.map(|Json(edit)| edit))
}

/// Keeps a type of another crate as JSON.
#[derive(Debug)]
pub(crate) struct Json<T>(pub T);

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self, out: Assign<'_>) -> rusqlite::Result<()> {
        to_json(&self.0, out)
    }
}

impl<T: for<'de> Deserialize<'de>> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        from_json(value).map(Self)
    }
}

impl ToSql for Change {
    fn to_sql(&self, out: Assign<'_>) -> rusqlite::Result<()> {
        to_json(self, out)
    }
}

impl FromSql for Change {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        from_json(value)
    }
}

impl ToSql for Undo {
    fn to_sql(&self, out: Assign<'_>) -> rusqlite::Result<()> {
        to_json(self, out)
    }
}

impl FromSql for Undo {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        from_json(value)
    }
}
