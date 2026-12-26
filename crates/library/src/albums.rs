//! Albums beyond the sync, which the server alone knows all of: those shared with the user, those that fill themselves,
//! and what others put into the user's own. Their list comes with every refresh; what is in them is read when they are
//! opened and again when it changed. The store keeps both, so they show offline as well.

use elea_editing::Image;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::header::CONTENT_DISPOSITION;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::backend::{Backend, Download, elea_id};
use crate::changes::{AlbumUndo, Change};
use crate::edits::{Source, bound};
use crate::elea::{self, code};
use crate::error::{Error, Result};
use crate::export;
use crate::media::{self, MediaKind};
use crate::model::{AlbumChanged, AlbumEntry, AlbumOrder, ImageSize, Rendition};
use crate::stay::Stay;
use crate::store::{Kept, SeenAsset, rendition_version};
use crate::{Event, Inner, Library, MAX_COMMAND_ASSETS, Scope, ServerKind, Session, lock};

/// Assets per request, the most the server gives.
pub(crate) const PAGE: u32 = 500;

/// The shortest pause between two rounds of reading albums again, since a running import has the server tell of changes
/// all the time.
const LEAST_PAUSE: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub(crate) struct Albums {
    /// How often each album is open, which is then kept up to date.
    open: Mutex<HashMap<String, u32>>,
    /// One for each album, so that what is in it is read once at a time.
    reading: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Wakes the task that reads albums again.
    outdated: Notify,
    /// Held while a picture of somebody else's is kept and while those are deleted that no album shows any more, so
    /// that none on its way outlives that.
    pictures: Mutex<()>,
}

/// Who asks for albums, and for how long the answers may be kept.
struct Reader<'a> {
    client: &'a elea::Client,
    stay: &'a Stay,
    user: &'a str,
}

impl Session {
    fn album_reader(&self) -> Option<Reader<'_>> {
        let Backend::Elea(client) = &self.backend else { return None };
        Some(Reader { client, stay: &self.stay, user: &self.file.user_id })
    }
}

impl Library {
    /// Reads what is in an album and keeps it up to date until [`Library::close_album`]. [`Event::AlbumRead`] tells how
    /// the first of that went.
    pub fn open_album(&self, id: &str) {
        *lock(&self.inner.albums.open).entry(id.to_owned()).or_default() += 1;
        match self.inner.live_session().map(|session| session.backend) {
            Some(Backend::Immich(_)) => self.refresh_members(&Scope::Album(id.to_owned())),
            _ => self.read_album(id),
        }
    }

    /// Ends what one [`Library::open_album`] began.
    pub fn close_album(&self, id: &str) {
        let mut open = lock(&self.inner.albums.open);
        if let Some(count) = open.get_mut(id) {
            *count -= 1;
            if *count == 0 {
                open.remove(id);
            }
        }
    }

    pub(crate) fn read_album(&self, id: &str) {
        let (inner, id) = (Arc::clone(&self.inner), id.to_owned());
        self.inner.runtime.spawn(async move {
            let problem = match inner.live_session() {
                Some(session) => inner.read_album(&session, &id).await.err(),
                None => Some(Error::SignedOut),
            };
            inner.events.send(Event::AlbumRead(id, problem.map(|error| (error.kind(), error.to_string()))));
        });
    }

    /// Makes an album of the user's and returns its id. Elea only, like the other changes of whole albums.
    pub fn create_album(&self, name: &str) -> Result<String> {
        let album = Uuid::now_v7().to_string();
        self.change_album(Change::CreateAlbum { album: album.clone(), name: name.to_owned() })?;
        Ok(album)
    }

    pub fn rename_album(&self, album: &str, name: &str) -> Result<()> {
        self.change_album(Change::RenameAlbum { album: album.to_owned(), name: name.to_owned() })
    }

    /// Deletes an album of the user's for everyone who sees it. What is in it stays in the library.
    pub fn delete_album(&self, album: &str) -> Result<()> {
        self.change_album(Change::DeleteAlbum { album: album.to_owned() })
    }

    pub fn add_to_album(&self, album: &str, keys: &[i64]) -> Result<AlbumChanged> {
        self.change_in_album(album, keys, true)
    }

    /// Also takes out what others added to an album of the user's.
    pub fn remove_from_album(&self, album: &str, keys: &[i64]) -> Result<AlbumChanged> {
        self.change_in_album(album, keys, false)
    }

    fn change_in_album(&self, album: &str, keys: &[i64], adds: bool) -> Result<AlbumChanged> {
        self.queue_through(|kind| {
            let most = if kind == ServerKind::Elea { MAX_COMMAND_ASSETS } else { usize::MAX };
            let undo = self.inner.store.enqueue_in_album(album, keys, adds, most)?;
            if undo.is_empty() {
                return Ok(AlbumChanged::default());
            }
            let count = undo.iter().map(|part| part.ids.len()).sum();
            let undo =
                serde_json::to_string(&undo).map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
            Ok(AlbumChanged { count, undo })
        })
    }

    fn change_album(&self, change: Change) -> Result<()> {
        self.queue_through(|kind| match kind {
            ServerKind::Elea => self.inner.store.enqueue(&[change]),
            ServerKind::Immich => Err(Error::Unsupported),
        })
    }

    /// Takes back what [`Library::add_to_album`] or [`Library::remove_from_album`] did.
    pub fn undo_in_album(&self, undo: &str) -> Result<()> {
        // Made by this library a moment ago, so one it cannot read is none.
        let undo: Vec<AlbumUndo> = serde_json::from_str(undo).map_err(|_| Error::Unsupported)?;
        self.queue_through(|kind| {
            let change = match kind {
                ServerKind::Elea => Change::UndoInAlbum,
                // Immich knows no undo.
                ServerKind::Immich => AlbumUndo::opposite,
            };
            self.inner.store.enqueue(&undo.into_iter().map(change).collect::<Vec<_>>())
        })
    }

    /// Has an album of the user's shown by the asset with this key, or by the one the server picks. Elea only.
    pub fn set_album_cover(&self, album: &str, key: Option<i64>) -> Result<()> {
        self.queue_through(|kind| match kind {
            ServerKind::Elea => self.inner.store.enqueue_cover(album, key),
            ServerKind::Immich => Err(Error::Unsupported),
        })
    }

    /// Queues something that the store then shows, unless the account may change nothing.
    pub(crate) fn queue_through<T>(&self, queue: impl FnOnce(ServerKind) -> Result<T>) -> Result<T> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.read_only {
            return Err(elea_immich::Error::ReadOnly.into());
        }
        let queued = session.stay.keep(|| queue(session.file.kind)).ok_or(Error::SignedOut)??;
        self.queued();
        Ok(queued)
    }

    /// What an album says about an asset in it; `None` when it says nothing.
    pub fn album_entry(&self, album: &str, key: i64) -> Result<Option<AlbumEntry>> {
        self.inner.store.album_entry(album, key)
    }

    /// The picture of an asset the user sees through an album alone.
    pub(crate) fn seen_picture(
        &self,
        source: Source,
        key: i64,
        asset: &SeenAsset,
        size: ImageSize,
    ) -> Result<Rendition> {
        let (kind, is_preview) = match size {
            ImageSize::Small | ImageSize::Regular => (MediaKind::SeenThumbnail, false),
            ImageSize::Large | ImageSize::Full => (MediaKind::SeenPreview, true),
        };
        let version = rendition_version(asset.thumbhash.as_deref());
        let bytes = if let Some(bytes) = self.inner.media.read(kind, &asset.id, Some(version))? {
            bytes
        } else if source == Source::Cache {
            return Err(Error::NotKept);
        } else {
            let session = self.live_session()?;
            let Backend::Elea(client) = &session.backend else { return Err(Error::UnknownAsset) };
            let (album, id) = (elea_id(&asset.album)?, elea_id(&asset.id)?);
            let fetched = self.inner.runtime.block_on(client.album_rendition(album, id, is_preview));
            let bytes = self.inner.noting(client, fetched)?;
            let keep = || {
                let _pictures = lock(&self.inner.albums.pictures);
                if self.inner.store.seen_asset(key)?.is_none() {
                    return Err(Error::UnknownAsset);
                }
                self.inner.media.write(kind, &asset.id, Some(version), &bytes)
            };
            session.stay.keep(keep).ok_or(Error::SignedOut)??;
            bytes
        };
        Ok(Rendition { image: media::decode(&bytes, bound(size))?, version, stands_in: false })
    }

    /// Saves the file of an asset the user sees through an album alone, which has to allow that.
    pub(crate) fn export_seen(&self, seen: &SeenAsset, directory: &Path) -> Result<PathBuf> {
        let Backend::Elea(client) = self.backend()? else { return Err(Error::Unsupported) };
        let (album, asset) = (elea_id(&seen.album)?, elea_id(&seen.id)?);
        let exported = self.inner.runtime.block_on(async {
            let response = client.album_original(album, asset).await?;
            // What a hotel's sign-in page answers is not the file.
            let Some(name) = response.headers().get(CONTENT_DISPOSITION).and_then(export::attachment_name) else {
                return Err(elea::Error::Malformed("no file for a download".to_owned()).into());
            };
            let name = export::file_name(&name, &seen.id);
            export::save(directory, &name, async { Ok(Download::Elea(response)) }).await
        });
        self.inner.noting(&client, exported)
    }

    pub(crate) fn seen_placeholder(asset: &SeenAsset) -> Option<Image> {
        asset.thumbhash.as_deref().and_then(media::placeholder)
    }
}

impl Inner {
    /// Fetches the list of albums. Without an answer to it, it stays as it was, which is no reason not to go on unless
    /// there would be none to anything else.
    pub(crate) async fn fetch_albums(&self, session: &Session) -> Result<()> {
        let Some(Reader { client, stay, user }) = session.album_reader() else { return Ok(()) };
        match client.albums().await {
            Ok(albums) => self.settle(stay, || self.store.keep_albums(&albums, user)),
            Err(error @ (elea::Error::Network(_) | elea::Error::SignedOut)) => Err(error.into()),
            Err(_) => Ok(()),
        }
    }

    /// Has the albums read again that are open or that changed since they were read.
    pub(crate) fn albums_may_be_outdated(&self) {
        self.albums.outdated.notify_one();
    }

    /// Deletes the pictures of others that no album shows the user any more.
    pub(crate) fn drop_unseen_pictures(&self) -> Result<()> {
        let _pictures = lock(&self.albums.pictures);
        self.media.keep_seen(|id| self.store.is_seen(id))
    }

    /// Reads what is in an album from the server, unless the sync brings all of it, and in which order it came there if
    /// the album shows by that.
    async fn read_album(&self, session: &Session, album: &str) -> Result<()> {
        let Some(reader) = session.album_reader() else { return Ok(()) };
        let reading = Arc::clone(lock(&self.albums.reading).entry(album.to_owned()).or_default());
        let _reading = reading.lock().await;
        // Not known here is not known to the server either, once the list was fetched.
        if !self.store.is_beyond_sync(album)? {
            return Ok(());
        }
        let read = self.read_entries(&reader, album).await;
        let read = match read {
            Ok(()) if self.store.album_order(album)? == AlbumOrder::Added => self.read_added(&reader, album).await,
            read => read,
        };
        match self.noting(reader.client, read) {
            Err(Error::Elea(error)) if error.code() == Some(code::ALBUM_NOT_FOUND) => {
                self.settle(reader.stay, || self.store.forget_album(album))
            }
            read => read,
        }
    }

    async fn read_entries(&self, Reader { client, stay, user }: &Reader<'_>, album: &str) -> Result<()> {
        let id = elea_id(album)?;
        let (mut seen, mut taken_at, mut offset) = (Vec::new(), None, 0);
        loop {
            let page = client.album_items(id, elea_protocol::AlbumOrder::Oldest, offset, PAGE).await?;
            let mut is_there = true;
            self.settle(stay, || {
                let kept = self.store.keep_entries(album, &page.items, user, &mut seen, &mut taken_at)?;
                is_there = kept.is_some();
                Ok(kept.unwrap_or_default())
            })?;
            if !is_there {
                return Ok(());
            }
            // A page with nothing on it ends the album even if the server says more follows.
            if !page.has_more || page.items.is_empty() {
                break;
            }
            offset = offset.saturating_add(u32::try_from(page.items.len()).unwrap_or(u32::MAX));
        }
        self.settle(stay, || self.store.keep_read(album, &seen, jiff::Timestamp::now().as_second()))
    }

    async fn read_added(&self, Reader { client, stay, .. }: &Reader<'_>, album: &str) -> Result<()> {
        let id = elea_id(album)?;
        let mut ids: Vec<String> = Vec::new();
        loop {
            let offset = u32::try_from(ids.len()).unwrap_or(u32::MAX);
            let page = client.album_items(id, elea_protocol::AlbumOrder::Added, offset, PAGE).await?;
            ids.extend(page.items.iter().map(|item| item_id(item).to_string()));
            if !page.has_more || page.items.is_empty() {
                break;
            }
        }
        self.settle(stay, || Ok(Kept { changed: self.store.keep_added(album, &ids)?, removed: false }))
    }

    /// Keeps something through the stay of the account and does what follows from it.
    fn settle(&self, stay: &Stay, keep: impl FnOnce() -> Result<Kept>) -> Result<()> {
        let kept = stay.keep(|| {
            let kept = keep()?;
            if kept.removed {
                self.drop_unseen_pictures()?;
            }
            Ok::<_, Error>(kept)
        });
        if kept.ok_or(Error::SignedOut)??.changed {
            self.events.send(Event::Changed);
        }
        Ok(())
    }
}

/// The id of the asset an item of an album is about.
pub(crate) fn item_id(item: &elea_protocol::AlbumItem) -> Uuid {
    match &item.asset {
        elea_protocol::AlbumAsset::Library(asset) => asset.id,
        elea_protocol::AlbumAsset::Album(shared) => shared.picture.id,
    }
}

/// Reads albums again whenever they may be outdated, for as long as the library is open.
pub(crate) fn start_reading(inner: &Arc<Inner>) {
    let library = Arc::downgrade(inner);
    let albums = Arc::clone(&inner.albums);
    inner.runtime.spawn(async move {
        loop {
            albums.outdated.notified().await;
            let started = Instant::now();
            // Holds the library only while it reads, so closing it ends this task.
            let Some(inner) = library.upgrade() else { return };
            if let Some(session) = inner.live_session() {
                // What fails stays as it was read before, and the next refresh asks again.
                for album in outdated(&inner).unwrap_or_default() {
                    if inner.read_album(&session, &album).await.is_err() {
                        break;
                    }
                }
            }
            drop(inner);
            tokio::time::sleep(LEAST_PAUSE.max(started.elapsed() * 4)).await;
        }
    });
}

/// The open albums first.
fn outdated(inner: &Inner) -> Result<Vec<String>> {
    let mut albums: Vec<String> = lock(&inner.albums.open).keys().cloned().collect();
    let changed = inner.store.outdated_albums(jiff::Timestamp::now().as_second())?;
    albums.extend(changed.into_iter().filter(|album| !lock(&inner.albums.open).contains_key(album)));
    Ok(albums)
}
