//! The Elea backend against a real server.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use elea_protocol::{
    Adjustments, AlbumAssets, AlbumName, AssetSelection, AssetSummary, Collection, Command, CropArea, EditState,
    EditStyle, LeaveKeep, LibraryKind, PeopleMerge, Perspective, PhotoEdit, PhotoEditChange, PhotoTurn, StylesToFit,
    Vignette,
};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::testing::{MemorySecrets, PASSWORD, TestServer, User, open, paths, queue, wait_for, wait_until};
use super::{Client, Error as EleaError, sync};
use crate::backend::Backend;
use crate::changes::Change;
use crate::map::{Style, Tile};
use crate::stay::Stay;
use crate::store::{Store, rendition_version};
use crate::{
    BrowserPages, CityNames, EditStatus, Edited, Error, ErrorKind, Event, FaceChoice, FacePlace, FittingProblem,
    ImageSize, Library, LibraryFilter, Originals, Phrase, Ratio, Scope, ServerKind, Setting, Stage, Styled, Styling,
    Tilt, Whose, flags,
};

pub(super) const DEVICE: &str = "test-host";
pub(super) const ASSET: &str = "0b6c9a3e-8f2d-4a71-9c55-1e2f3a4b5c6d";

/// A device of `user` and a store of its own, for syncing without a library around them.
fn mirror(server: &TestServer, user: &User) -> (Client, Store, tempfile::TempDir) {
    let base = elea_immich::parse_server_address(&server.url).expect("address");
    let device =
        server.runtime.block_on(Client::create_device(&base, &user.username, PASSWORD, DEVICE)).expect("a device");
    let client = Client::new(base, &device.token).expect("client");
    let directory = tempfile::tempdir().expect("temp dir");
    let store = Store::open(&directory.path().join("library.sqlite3")).expect("store");
    (client, store, directory)
}

/// Syncs `store` up to the server's latest change, `rows` a page.
fn sync_all(server: &TestServer, client: &Client, store: &Store, rows: u32) {
    let epoch = store.begin_refresh();
    server.runtime.block_on(sync::run(client, store, &Stay::default(), epoch, rows)).expect("sync");
}

fn ids(store: &Store, scope: &Scope) -> HashSet<String> {
    let rows = store.timeline(scope, LibraryFilter::All, 0).expect("timeline");
    rows.into_iter().map(|row| store.asset_id(row.key).expect("id").expect("an asset")).collect()
}

pub(super) fn shown(library: &Library, scope: &Scope) -> HashSet<String> {
    let rows = library.timeline(scope).expect("timeline");
    rows.into_iter().map(|row| library.asset_id(row.key).expect("id")).collect()
}

fn key_of(library: &Library, scope: &Scope, id: Uuid) -> i64 {
    let rows = library.timeline(scope).expect("timeline");
    rows.into_iter().find(|row| library.asset_id(row.key).expect("id") == id.to_string()).expect("the asset").key
}

pub(super) fn set(ids: &[Uuid]) -> HashSet<String> {
    ids.iter().map(Uuid::to_string).collect()
}

fn trash_for_good(server: &TestServer, user: &User, id: Uuid) {
    assert_eq!(server.command(user, Command::Trash(AssetSelection { asset_ids: vec![id] })), 200);
    assert_eq!(server.command(user, Command::DeletePermanently(AssetSelection { asset_ids: vec![id] })), 200);
}

/// Opens a library and signs `user` in, then waits for the first sync to show `expected` assets.
pub(super) fn signed_in(
    server: &TestServer,
    user: &User,
    expected: usize,
) -> (Library, std::sync::mpsc::Receiver<Event>, tempfile::TempDir, MemorySecrets) {
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, events) = open(&paths(&directory), &secrets);
    library.sign_in_elea(&server.url, &user.username, PASSWORD, DEVICE).expect("sign in");
    wait_until(&events, || library.timeline(&Scope::Library).expect("timeline").len() == expected);
    (library, events, directory, secrets)
}

/// Looks again whenever a file went away before it was read, as `account.tmp` does when the first sync saves what the
/// server can do: the sync goes on meanwhile, and what was missed is there under another name.
fn assert_no_file_holds(directory: &std::path::Path, secret: &str) {
    let mut missed = true;
    while missed {
        missed = false;
        for entry in walk(directory) {
            let bytes = match std::fs::read(&entry) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    missed = true;
                    continue;
                }
                Err(error) => panic!("{} cannot be read: {error}", entry.display()),
            };
            assert!(
                !bytes.windows(secret.len()).any(|window| window == secret.as_bytes()),
                "{} holds the token",
                entry.display()
            );
        }
    }
}

#[test]
fn signs_in_with_a_device_token_and_signs_out_by_revoking_it() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, events) = open(&paths(&directory), &secrets);

    let wrong = library.sign_in_elea(&server.url, "anna", "not the password", DEVICE).expect_err("a wrong password");
    assert_eq!(wrong.kind(), ErrorKind::InvalidCredentials);
    assert!(library.account().is_none());
    assert_eq!(server.devices(&anna), Vec::<String>::new());

    let account = library.sign_in_elea(&server.url, "anna", PASSWORD, DEVICE).expect("sign in");
    assert_eq!((account.kind, account.login.as_str(), account.user_name.as_str()), (ServerKind::Elea, "anna", "ANNA"));
    assert!(!account.expired);
    assert_eq!(server.devices(&anna), vec![DEVICE.to_owned()]);
    let token = secrets.0.lock().expect("lock").values().next().cloned().expect("the token in the secrets");
    assert_no_file_holds(directory.path(), &token);
    wait_until(&events, || shown(&library, &Scope::Library) == set(&[asset]));
    assert_no_file_holds(directory.path(), &token);

    library.sign_out().expect("sign out");
    assert!(library.account().is_none());
    assert!(secrets.0.lock().expect("lock").is_empty());
    assert_eq!(server.devices(&anna), Vec::<String>::new());
    assert_eq!(library.timeline(&Scope::Library).expect("timeline").len(), 0);
}

#[test]
fn a_refresh_that_outlives_the_library_reports_nothing() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    server.upload(&anna, 1);
    let directory = tempfile::tempdir().expect("temp dir");
    let dropped = Arc::new(AtomicBool::new(false));
    let late = Arc::new(AtomicBool::new(false));
    let (sender, events) = channel();
    let sink = {
        let (dropped, late, sender) = (Arc::clone(&dropped), Arc::clone(&late), Mutex::new(sender));
        move |event| {
            if dropped.load(Ordering::SeqCst) {
                late.store(true, Ordering::SeqCst);
            }
            let _ = sender.lock().expect("lock").send(event);
        }
    };
    let library = Library::open(paths(&directory), Box::new(MemorySecrets::default()), Box::new(sink)).expect("open");

    // Signing in starts a refresh, which is still running when the library goes.
    library.sign_in_elea(&server.url, &anna.username, PASSWORD, DEVICE).expect("sign in");
    drop(library);
    dropped.store(true, Ordering::SeqCst);

    let ended = loop {
        match events.recv_timeout(Duration::from_secs(20)) {
            Ok(_) => {}
            Err(ended) => break ended,
        }
    };
    assert_eq!(ended, RecvTimeoutError::Disconnected, "the sink went with the library");
    assert!(!late.load(Ordering::SeqCst), "an event arrived after the library was dropped");
}

fn pages() -> BrowserPages {
    BrowserPages { done: "Back to the app".to_owned(), refused: "Not for this app".to_owned() }
}

/// Starts a sign-in through the browser on a thread of its own and returns the page the app opened.
fn sign_in_with_browser(
    server: &TestServer,
    library: &Arc<Library>,
) -> (String, std::thread::JoinHandle<crate::Result<crate::Account>>) {
    let (opened, page) = std::sync::mpsc::channel();
    let (library, url) = (Arc::clone(library), server.url.clone());
    let signing_in = std::thread::spawn(move || {
        library.sign_in_elea_with_browser(&url, DEVICE, &pages(), |page| opened.send(page.to_owned()).expect("send"))
    });
    (page.recv().expect("the app opened a page"), signing_in)
}

#[test]
fn signs_in_through_the_browser() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, _events) = open(&paths(&directory), &secrets);
    let library = Arc::new(library);

    let (page, signing_in) = sign_in_with_browser(&server, &library);
    assert!(page.starts_with(&format!("{}/app-sign-in?request=", server.url)), "{page}");
    let back = server.approve_app_sign_in(&anna, &page);
    let (status, refused) = server.browse(&back.replace("state=", "state=forged"));
    assert_eq!(status, 404);
    assert!(refused.contains("Not for this app"), "{refused}");
    let (status, landed) = server.browse(&back);
    assert_eq!(status, 200);
    assert!(landed.contains("Back to the app"), "{landed}");

    let account = signing_in.join().expect("joined").expect("signed in");
    assert_eq!((account.kind, account.login.as_str()), (ServerKind::Elea, "anna"));
    assert_eq!(library.account().map(|account| account.login), Some("anna".to_owned()));
    assert_eq!(server.devices(&anna), vec![DEVICE.to_owned()]);
    assert_eq!(secrets.0.lock().expect("lock").len(), 1);
}

#[test]
fn a_sign_in_cancelled_in_the_browser_ends_without_a_device() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, _events) = open(&paths(&directory), &secrets);
    let library = Arc::new(library);

    let (page, signing_in) = sign_in_with_browser(&server, &library);
    let back = server.cancel_app_sign_in(&anna, &page);
    let (status, landed) = server.browse(&back);
    assert_eq!(status, 200);
    assert!(landed.contains("Back to the app"), "{landed}");

    let cancelled = signing_in.join().expect("joined").expect_err("cancelled");
    assert_eq!(cancelled.kind(), ErrorKind::Cancelled);
    assert!(library.account().is_none());
    assert_eq!(server.devices(&anna), Vec::<String>::new());
    assert!(secrets.0.lock().expect("lock").is_empty());
}

#[test]
fn a_sign_in_through_the_browser_can_be_cancelled_in_the_app() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, _events) = open(&paths(&directory), &secrets);
    let library = Arc::new(library);

    let (page, signing_in) = sign_in_with_browser(&server, &library);
    library.cancel_browser_sign_in();
    let cancelled = signing_in.join().expect("joined").expect_err("cancelled");
    assert_eq!(cancelled.kind(), ErrorKind::Cancelled);

    let late = server.approve_app_sign_in(&anna, &page);
    assert!(server.try_browse(&late).is_none(), "nobody listens any more");
    assert!(library.account().is_none());
}

pub(super) fn walk(directory: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).expect("directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

#[test]
fn syncs_page_by_page_and_buries_what_went_away() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    let assets: Vec<Uuid> = (1..=5).map(|seed| server.upload(&anna, seed)).collect();
    let album = Uuid::now_v7();
    assert_eq!(
        server.command(&anna, Command::CreateAlbum(AlbumName { album_id: album, name: "Trip".to_owned() })),
        200
    );
    let entries = AlbumAssets { album_id: album, asset_ids: assets[..2].to_vec() };
    assert_eq!(server.command(&anna, Command::AddToAlbum(entries)), 200);

    let (client, store, _directory) = mirror(&server, &anna);
    sync_all(&server, &client, &store, 2);
    assert_eq!(ids(&store, &Scope::Library), set(&assets));
    let albums = store.albums().expect("albums");
    assert_eq!(albums.iter().map(|album| (album.name.as_str(), album.count)).collect::<Vec<_>>(), [("Trip", 2)]);
    assert_eq!(ids(&store, &Scope::Album(album.to_string())), set(&assets[..2]));

    let removed = AlbumAssets { album_id: album, asset_ids: vec![assets[0]] };
    assert_eq!(server.command(&anna, Command::RemoveFromAlbum(removed)), 200);
    trash_for_good(&server, &anna, assets[4]);
    sync_all(&server, &client, &store, 2);
    assert_eq!(ids(&store, &Scope::Library), set(&assets[..4]));
    assert_eq!(ids(&store, &Scope::Album(album.to_string())), set(&assets[1..2]));
    assert_eq!(store.albums().expect("albums")[0].count, 1);
    assert!(ids(&store, &Scope::Trash).is_empty());

    assert_eq!(server.command(&anna, Command::DeleteAlbum(elea_protocol::AlbumSelection { album_id: album })), 200);
    sync_all(&server, &client, &store, 2);
    assert_eq!(store.albums().expect("albums").len(), 0);

    server.share(&anna, &[&bob]);
    server.move_to(&anna, &assets[..2], LibraryKind::Shared);
    let (bobs_client, bobs_store, _bobs_directory) = mirror(&server, &bob);
    sync_all(&server, &bobs_client, &bobs_store, 2);
    assert_eq!(ids(&bobs_store, &Scope::Library), set(&assets[..2]));
    assert!(bobs_store.has_shared_library().expect("libraries"));

    server.leave(&bob, LeaveKeep::Mine);
    sync_all(&server, &bobs_client, &bobs_store, 2);
    assert!(ids(&bobs_store, &Scope::Library).is_empty());
    assert!(!bobs_store.has_shared_library().expect("libraries"));
}

#[test]
fn an_asset_moved_between_the_libraries_keeps_its_key_and_albums() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let assets: Vec<Uuid> = (1..=5).map(|seed| server.upload(&anna, seed)).collect();
    let album = Uuid::now_v7();
    let name = "Trip".to_owned();
    assert_eq!(server.command(&anna, Command::CreateAlbum(AlbumName { album_id: album, name })), 200);
    let entries = AlbumAssets { album_id: album, asset_ids: assets.clone() };
    assert_eq!(server.command(&anna, Command::AddToAlbum(entries)), 200);
    server.share(&anna, &[]);
    let (client, store, _directory) = mirror(&server, &anna);
    let keys = || -> Vec<(i64, Option<String>)> {
        let rows = store.timeline(&Scope::Album(album.to_string()), LibraryFilter::All, 0).expect("timeline");
        rows.iter().map(|row| (row.key, store.asset_id(row.key).expect("id"))).collect()
    };
    sync_all(&server, &client, &store, 2);
    let before = keys();
    assert_eq!(before.len(), 5);

    // One row a page, so the page that takes an asset away is never the one that brings it back.
    server.move_to(&anna, &assets, LibraryKind::Shared);
    sync_all(&server, &client, &store, 1);

    assert_eq!(keys(), before);
    let origin = |key| store.origin(key).expect("origin").expect("an origin");
    assert!(before.iter().all(|(key, _)| origin(*key).shared));
}

#[test]
fn starts_over_when_the_server_cannot_continue_from_the_cursor() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let assets: Vec<Uuid> = (1..=3).map(|seed| server.upload(&anna, seed)).collect();
    let (client, store, directory) = mirror(&server, &anna);
    sync_all(&server, &client, &store, 2);
    assert_eq!(ids(&store, &Scope::Library), set(&assets));

    // A cursor ahead of the server, as after it was restored from a backup, which also hides this deletion.
    let connection = rusqlite::Connection::open(directory.path().join("library.sqlite3")).expect("connection");
    connection.execute("UPDATE sync_state SET cursor = '999999999'", []).expect("cursor");
    trash_for_good(&server, &anna, assets[0]);

    sync_all(&server, &client, &store, 2);
    assert_eq!(ids(&store, &Scope::Library), set(&assets[1..]));
    let state = store.sync_state().expect("state");
    assert!(!state.resyncing);
    assert_ne!(state.cursor.as_deref(), Some("999999999"));
}

#[test]
fn a_sync_for_the_account_before_brings_nothing() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    server.upload(&anna, 1);
    let (client, store, _directory) = mirror(&server, &anna);
    let stay = Stay::default();
    stay.end();
    store.clear().expect("clear");

    let synced = server.runtime.block_on(sync::run(&client, &store, &stay, store.begin_refresh(), 2));
    assert!(matches!(synced, Err(Error::SignedOut)), "{synced:?}");
    assert!(ids(&store, &Scope::Library).is_empty());
    let state = store.sync_state().expect("state");
    assert_eq!((state.cursor, state.resyncing), (None, false), "the next account starts from the first page");
}

#[test]
fn follows_the_servers_changes() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let first = server.upload(&anna, 1);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);

    // Uploaded by another client of hers; only the event stream tells the library.
    let second = server.upload(&anna, 2);
    wait_until(&events, || shown(&library, &Scope::Library) == set(&[first, second]));
    assert_eq!(
        server.command(
            &anna,
            Command::SetFavourite(elea_protocol::FavouriteChange { asset_ids: vec![first], favourite: true })
        ),
        200
    );
    wait_until(&events, || shown(&library, &Scope::Favorites) == set(&[first]));
}

#[test]
fn names_the_place_an_asset_was_taken_as_the_server_found_it() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let munich = server.upload_at(&anna, 1, 48.1374, 11.5755);
    let nowhere = server.upload(&anna, 2);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);

    // The server looks the place up after the upload, and the sync brings it when it has.
    wait_until(&events, || !library.places().expect("places").is_empty());
    let places = library.places().expect("places");
    assert_eq!(places.len(), 1);
    let place = &places[0];
    assert_eq!(
        (place.city.as_str(), place.country.as_deref(), place.country_code.as_deref(), place.count),
        ("Munich", None, Some("DE"), 1)
    );
    let german = elea_protocol::PlaceNames { city: "München".to_owned(), region: Some("Bayern".to_owned()) };
    assert_eq!((place.region.as_deref(), place.german.as_ref()), (Some("Bavaria"), Some(&german)));
    let location = place.location.expect("where the place is");
    assert!((location.latitude - 48.137).abs() < 0.01 && (location.longitude - 11.575).abs() < 0.01);
    assert_eq!(place.cover, key_of(&library, &Scope::Library, munich));
    assert_eq!(shown(&library, &Scope::Place("Munich".to_owned())), set(&[munich]), "the place finds its assets");

    let key = key_of(&library, &Scope::Library, munich);
    let names = CityNames { city: "Munich".to_owned(), german: Some("München".to_owned()) };
    assert_eq!(library.place(key).expect("place"), Some(names));
    let details = library.details(key).expect("details");
    assert_eq!(details.german_place.as_ref(), Some(&german));
    let found = library.find_places("münch").expect("found").into_iter().next().expect("a place");
    assert_eq!((found.city.as_str(), found.german.as_ref()), ("Munich", Some(&german)));
    let details = details.asset;
    assert_eq!(
        (details.city.as_deref(), details.state.as_deref(), details.country.as_deref()),
        (Some("Munich"), Some("Bavaria"), None)
    );
    assert_eq!(details.country_code.as_deref(), Some("DE"));
    assert_eq!(library.place(key_of(&library, &Scope::Library, nowhere)).expect("place"), None);
    let details = library.details(key_of(&library, &Scope::Library, nowhere)).expect("details").asset;
    assert_eq!((details.city, details.country_code), (None, None));
}

/// Leaves the store in `directory` as an update from before the German names does: without them, and to be read again
/// from the start.
fn forget_german_names(directory: &tempfile::TempDir) {
    let store = walk(directory.path()).into_iter().find(|path| path.ends_with("library.sqlite3")).expect("the store");
    let connection = rusqlite::Connection::open(store).expect("connection");
    let update = "UPDATE assets SET region = NULL, city_de = NULL, region_de = NULL;
        UPDATE sync_state SET cursor = NULL, resyncing = 1;";
    connection.execute_batch(update).expect("as before");
}

fn german_names(places: Vec<crate::PlaceSummary>) -> Vec<String> {
    places.into_iter().filter_map(|place| Some(place.german?.city)).collect()
}

#[test]
fn reading_the_library_again_for_the_german_names_loses_nothing() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let munich = server.upload_at(&anna, 1, 48.1374, 11.5755);
    let other = server.upload(&anna, 2);
    server.wait_for_picture(&anna, munich);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 2);
    wait_until(&events, || !library.places().expect("places").is_empty());
    let key = key_of(&library, &Scope::Library, munich);
    let picture = library.image(key, ImageSize::Regular).expect("the picture").image;

    // Changed while the server is away, just before the update.
    server.stop();
    library.set_favorite(&[key], true).expect("favourite");
    wait_until(&events, || queue(&library).held_up.is_some_and(|(kind, _)| kind == ErrorKind::Offline));
    drop(library);
    forget_german_names(&directory);

    let (library, events) = open(&paths(&directory), &secrets);
    assert_eq!(shown(&library, &Scope::Library), set(&[munich, other]), "all there before the server answers");
    assert_eq!(shown(&library, &Scope::Favorites), set(&[munich]));
    assert_eq!(queue(&library).pending, 1);
    assert_eq!(library.place(key).expect("place"), Some(CityNames { city: "Munich".to_owned(), german: None }));
    assert_eq!(library.image(key, ImageSize::Regular).expect("kept").image, picture, "without the server");

    server.restart();
    library.refresh();
    wait_until(&events, || {
        german_names(library.places().expect("places")) == ["München"] && queue(&library).pending == 0
    });
    assert!(server.asset(&anna, munich).expect("the photo").favourite, "the change reached the server");
    assert_eq!(shown(&library, &Scope::Library), set(&[munich, other]));
    assert_eq!(key_of(&library, &Scope::Favorites, munich), key, "the same photo as before");
}

#[test]
fn reading_the_library_again_goes_on_where_it_was_interrupted() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let assets: Vec<Uuid> = (1..=6).map(|seed| server.upload_at(&anna, seed, 48.1374, 11.5755)).collect();
    let (client, store, directory) = mirror(&server, &anna);
    wait_until_placed(&server, &anna, &assets);
    sync_all(&server, &client, &store, 100);
    let favourite = Change::Favorite { ids: vec![assets[0].to_string()], favorite: true };
    store.enqueue(&[favourite]).expect("a change");
    drop(store);
    forget_german_names(&directory);
    // Gone on the server while the app was not running.
    trash_for_good(&server, &anna, assets[5]);

    // Two rows a page, and the app ends after each.
    let path = directory.path().join("library.sqlite3");
    let mut pages = 0;
    loop {
        let store = Store::open(&path).expect("store");
        let state = store.sync_state().expect("state");
        assert!(state.resyncing);
        assert_eq!(state.cursor.is_some(), pages > 0, "goes on after the page before");
        let page = server.runtime.block_on(client.sync(state.cursor.as_deref(), 2)).expect("a page");
        store.apply_page(&page, store.begin_refresh()).expect("apply");
        pages += 1;
        if !page.rows.has_more {
            break;
        }
        assert_eq!(ids(&store, &Scope::Library), set(&assets), "nothing is missing meanwhile");
    }
    assert!(pages > 3, "{pages} pages");

    let store = Store::open(&path).expect("store");
    assert!(!store.sync_state().expect("state").resyncing);
    assert_eq!(ids(&store, &Scope::Library), set(&assets[..5]), "what is gone on the server went at the end");
    assert_eq!(german_names(store.places(LibraryFilter::All).expect("places")), ["München"]);
    assert_eq!(store.pending_changes().expect("queue"), 1);
    assert_eq!(ids(&store, &Scope::Favorites), set(&assets[..1]), "the change is still on top");
}

/// Waits until the server found where `assets` were taken.
fn wait_until_placed(server: &TestServer, user: &User, assets: &[Uuid]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !assets.iter().all(|&id| server.asset(user, id).is_some_and(|asset| asset.place.is_some())) {
        assert!(Instant::now() < deadline, "the server names no places");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until no event came for a second, and returns the events until then.
fn settle(events: &std::sync::mpsc::Receiver<Event>) -> Vec<Event> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut seen = Vec::new();
    while let Ok(event) = events.recv_timeout(std::time::Duration::from_secs(1)) {
        assert!(std::time::Instant::now() < deadline, "events keep coming: {seen:?}");
        seen.push(event);
    }
    seen
}

/// Drops the library once no refresh runs, which would end in its store after the drop and see what happens then.
pub(super) fn quit(library: Library, events: &std::sync::mpsc::Receiver<Event>) {
    settle(events);
    drop(library);
}

#[test]
fn an_event_for_something_the_sync_does_not_deliver_leaves_the_library_as_it_is() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    let asset = server.upload(&bob, 1);
    server.share(&anna, &[]);
    let (library, events, _directory, _secrets) = signed_in(&server, &bob, 1);
    settle(&events);

    // An invitation moves bob's latest change, but a sync brings him no rows.
    server.invite(&anna, &bob);
    wait_for(&events, |event| *event == Event::RefreshFinished);
    let seen = settle(&events);
    assert!(!seen.iter().any(|event| matches!(event, Event::RefreshFailed(..))), "{seen:?}");
    assert_eq!(shown(&library, &Scope::Library), set(&[asset]));
    assert!(!library.has_shared_library().expect("libraries"));
}

#[test]
fn plays_videos_through_the_local_proxy() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let video = server.upload_video(&anna);
    let (library, _events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, video);
    assert_ne!(library.timeline(&Scope::Collection(Collection::Videos)).expect("videos")[0].flags & flags::VIDEO, 0);
    let fetch = |range: Option<&str>| {
        let url = library.video_url(key, false).expect("a video url");
        server.runtime.block_on(async {
            let request = reqwest::Client::new().get(url);
            let request = match range {
                Some(range) => request.header(reqwest::header::RANGE, range),
                None => request,
            };
            let response = request.send().await.expect("the proxy answers");
            let status = response.status().as_u16();
            let mime = response.headers().get(reqwest::header::CONTENT_TYPE).cloned();
            (status, mime, response.bytes().await.expect("body"))
        })
    };

    library.set_video_codecs("h264,aac");
    let (status, mime, body) = fetch(None);
    assert_eq!((status, mime.as_ref().and_then(|mime| mime.to_str().ok())), (200, Some("video/mp4")));
    assert_eq!(&body[4..8], b"ftyp");
    let (status, _, body) = fetch(Some("bytes=0-7"));
    assert_eq!((status, body.len()), (206, 8));

    // Nothing this player decodes: the server answers 202 until its transcode is made, and the proxy waits.
    library.set_video_codecs("vp9");
    let (status, _, body) = fetch(None);
    assert_eq!(status, 200);
    assert_eq!(&body[4..8], b"ftyp");
}

/// What a server answers for the light version and for the best the player decodes: a status and the `ETag`.
#[derive(Clone, Copy)]
struct Files {
    light: (u16, &'static str),
    best: (u16, &'static str),
}

/// A library whose server has the video of [`ASSET`] as `files` tells, with a log of what it is asked for.
struct Screening {
    runtime: tokio::runtime::Runtime,
    files: Arc<Mutex<Files>>,
    asked: Arc<Mutex<Vec<String>>>,
    library: Library,
    key: i64,
    _server: MockServer,
    _directory: tempfile::TempDir,
}

impl Screening {
    fn new(files: Files) -> Self {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let (files, asked) = (Arc::new(Mutex::new(files)), Arc::new(Mutex::new(Vec::new())));
        let answer = {
            let (files, asked) = (Arc::clone(&files), Arc::clone(&asked));
            move |request: &wiremock::Request| {
                let wants_light = request.url.query().is_some_and(|query| query.contains("quality=light"));
                let wanted = request.headers.get("if-match").and_then(|value| value.to_str().ok());
                let which = if wants_light { "light" } else { "best" };
                asked.lock().expect("lock").push(format!("{which} {}", wanted.unwrap_or("any")));
                let Files { light, best } = *files.lock().expect("lock");
                let (status, etag) = if wants_light { light } else { best };
                if wanted.is_some_and(|wanted| wanted != etag) {
                    return ResponseTemplate::new(412);
                }
                let response = ResponseTemplate::new(status).insert_header("etag", etag);
                if wants_light { response } else { response.insert_header("elea-has-light-version", "?1") }
            }
        };
        let server = runtime.block_on(async {
            let server = one_user().await;
            Mock::given(path(format!("/api/assets/{ASSET}/video"))).respond_with(answer).mount(&server).await;
            server
        });
        let directory = tempfile::tempdir().expect("temp dir");
        let (library, events) = open(&paths(&directory), &MemorySecrets::default());
        library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
        wait_for(&events, |event| *event == Event::RefreshFinished);
        let key = library.timeline(&Scope::Library).expect("timeline")[0].key;
        Self { runtime, files, asked, library, key, _server: server, _directory: directory }
    }

    fn url(&self, original: bool) -> String {
        self.library.video_url(self.key, original).expect("a video url")
    }

    fn change(&self, files: Files) {
        *self.files.lock().expect("lock") = files;
    }

    /// The status a player gets, and what the server was asked for on the way.
    fn get(&self, url: &str) -> (u16, Vec<String>) {
        let response = self.runtime.block_on(reqwest::get(url)).expect("the proxy answers");
        (response.status().as_u16(), std::mem::take(&mut *self.asked.lock().expect("lock")))
    }
}

fn asked(requests: &[&str]) -> Vec<String> {
    requests.iter().map(|&request| request.to_owned()).collect()
}

#[test]
fn a_player_gets_the_light_version_to_the_end() {
    let screening = Screening::new(Files { light: (200, "\"light\""), best: (200, "\"original\"") });
    let url = screening.url(false);
    assert_eq!(screening.get(&url), (200, asked(&["light any"])));
    assert_eq!(screening.get(&url), (200, asked(&["light \"light\""])));

    // Made again meanwhile, it may have other bytes.
    screening.change(Files { light: (200, "\"newer\""), best: (200, "\"original\"") });
    assert_eq!(screening.get(&url), (412, asked(&["light \"light\""])));
    screening.change(Files { light: (202, "\"light\""), best: (200, "\"original\"") });
    assert_eq!(screening.get(&url).0, 410);
    let fresh = screening.url(false);
    assert_ne!(url, fresh);
    screening.change(Files { light: (200, "\"newer\""), best: (200, "\"original\"") });
    assert_eq!(screening.get(&fresh), (200, asked(&["light any"])));
}

#[test]
fn a_player_stays_with_the_original_when_the_light_version_comes_later() {
    let making = Files { light: (202, ""), best: (200, "\"original\"") };
    let ready = Files { light: (200, "\"light\""), ..making };
    // Being made, impossible to make, and from a server that knows of none.
    for status in [202, 404, 400] {
        let screening = Screening::new(Files { light: (status, ""), ..making });
        let url = screening.url(false);
        assert_eq!(screening.get(&url), (200, asked(&["light any", "best any"])), "{status}");
        screening.change(ready);
        assert_eq!(screening.get(&url), (200, asked(&["best \"original\""])), "{status}");
        assert_eq!(screening.get(&screening.url(false)), (200, asked(&["light any"])), "{status}");
    }
}

#[test]
fn a_player_waits_for_the_light_version_when_it_decodes_nothing_else() {
    let screening = Screening::new(Files { light: (202, ""), best: (202, "") });
    let url = screening.url(false);
    let files = Arc::clone(&screening.files);
    let made = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        *files.lock().expect("lock") = Files { light: (200, "\"light\""), best: (200, "\"light\"") };
    });
    assert_eq!(screening.get(&url), (200, asked(&["light any", "best any", "light any"])));
    made.join().expect("made");

    let none = Files { light: (404, ""), best: (404, "") };
    screening.change(none);
    assert_eq!(screening.get(&screening.url(false)), (404, asked(&["light any", "best any"])));
}

#[test]
fn only_a_light_version_has_an_original_to_choose() {
    let screening = Screening::new(Files { light: (200, "\"light\""), best: (200, "\"original\"") });
    let library = &screening.library;
    let (light, original) = (screening.url(false), screening.url(true));
    assert!(!library.stands_in_for_original(&light).expect("nothing played"));
    assert_eq!(screening.get(&light).0, 200);
    assert_eq!(screening.get(&original), (200, asked(&["best any"])));
    assert!(library.stands_in_for_original(&light).expect("an answer"));
    assert!(!library.stands_in_for_original(&original).expect("an answer"));
    assert!(!library.stands_in_for_original("").expect("an answer"));
    screening.change(Files { light: (200, "\"light\""), best: (404, "") });
    assert!(library.stands_in_for_original(&light).is_err());

    // Not every build of FFmpeg decodes H.264.
    library.set_video_codecs("vp9,opus");
    screening.change(Files { light: (200, "\"light\""), best: (200, "\"original\"") });
    screening.asked.lock().expect("lock").clear();
    assert_eq!(screening.get(&screening.url(false)), (200, asked(&["best any"])));
}

#[test]
fn the_proxy_gives_nothing_without_its_token() {
    let screening = Screening::new(Files { light: (200, "\"light\""), best: (200, "\"original\"") });
    let url = screening.url(false);
    let (address, number) = url.rsplit_once('/').expect("a number");
    for wrong in [
        url.replacen("/videos/", "0/videos/", 1),
        format!("{address}/{}", number.parse::<u32>().expect("a number") + 1),
        format!("{address}/x"),
        format!("{url}/x"),
    ] {
        assert_eq!(screening.get(&wrong), (404, Vec::new()), "{wrong}");
    }
}

#[test]
fn what_the_server_draws_of_an_edit_is_known_without_it_too() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let info = |more| {
        let mut info = json!({ "version": "0.1.0", "needsSetup": false, "passkeys": true });
        info.as_object_mut().expect("an object").extend(more);
        ResponseTemplate::new(200).set_body_json(info)
    };
    let answer = Arc::new(Mutex::new(info(serde_json::Map::from_iter([("editing".to_owned(), json!(1))]))));
    let server = runtime.block_on(async {
        let (server, answer) = (one_user().await, Arc::clone(&answer));
        let answer = move |_: &wiremock::Request| answer.lock().expect("lock").clone();
        Mock::given(path("/api/server")).respond_with(answer).with_priority(1).mount(&server).await;
        server
    });
    let (directory, secrets) = (tempfile::tempdir().expect("temp dir"), MemorySecrets::default());
    let editing = |library: &Library| library.account().expect("an account").editing;
    let (library, events) = open(&paths(&directory), &secrets);
    library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    wait_for(&events, |event| *event == Event::RefreshFinished);
    assert_eq!(editing(&library), 1);

    *answer.lock().expect("lock") = ResponseTemplate::new(500);
    library.refresh();
    wait_for(&events, |event| matches!(event, Event::RefreshFailed(..)));
    assert_eq!(editing(&library), 1);
    drop(library);
    let (library, events) = open(&paths(&directory), &secrets);
    assert_eq!(editing(&library), 1, "from the last time");

    // As a server answers that does not know texture, clarity, dehazing and the vignette yet.
    *answer.lock().expect("lock") = info(serde_json::Map::new());
    library.refresh();
    wait_until(&events, || editing(&library) == 0);
}

#[test]
fn an_edit_says_that_there_is_no_perspective_only_where_the_server_knows_one() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let mut photo = Vec::new();
    let image = image::RgbImage::from_pixel(400, 300, image::Rgb([80, 90, 100]));
    image.write_to(&mut std::io::Cursor::new(&mut photo), image::ImageFormat::Jpeg).expect("a picture");
    let server = runtime.block_on(async {
        let server = one_user().await;
        let picture = ResponseTemplate::new(200).set_body_raw(photo, "image/jpeg");
        let pictures = path_regex(format!("^/api/assets/{ASSET}/(preview|thumbnail)$"));
        Mock::given(pictures).respond_with(picture).mount(&server).await;
        let taken = ResponseTemplate::new(200).set_body_json(json!({}));
        Mock::given(path("/api/commands")).respond_with(taken).mount(&server).await;
        server
    });
    let (directory, secrets) = (tempfile::tempdir().expect("temp dir"), MemorySecrets::default());
    let (library, events) = open(&paths(&directory), &secrets);
    library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    wait_for(&events, |event| *event == Event::RefreshFinished);
    let save = || {
        let key = library.timeline(&Scope::Library).expect("the timeline")[0].key;
        let mut editor = library.editor(key).expect("the editor");
        editor.turn(1);
        library.save_edit(key, &editor).expect("save");
        sent(&library, &events);
        let asked = runtime.block_on(server.received_requests()).expect("recorded");
        let command = asked.iter().rfind(|request| request.url.path() == "/api/commands").expect("a command");
        let command = command.body_json::<Value>().expect("JSON")["command"].take();
        let steps = command["steps"].as_array().expect("steps").clone();
        steps.iter().chain([&command]).map(|step| step["edit"].get("perspective").cloned()).collect::<Vec<_>>()
    };
    let said = save();
    assert!(said.len() > 1 && said.iter().all(Option::is_none), "it would refuse the edit: {said:?}");

    let updated = json!({ "version": "0.2.0", "needsSetup": false, "passkeys": true, "editing": 3 });
    let updated = ResponseTemplate::new(200).set_body_json(updated);
    runtime.block_on(Mock::given(path("/api/server")).respond_with(updated).with_priority(1).mount(&server));
    library.refresh();
    wait_until(&events, || library.account().expect("an account").editing == 3);
    let said = save();
    assert!(said.iter().all(|said| *said == Some(json!({}))), "{said:?}");
}

#[test]
fn the_tiles_of_the_map_come_through_the_server_and_stay_for_offline() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    // What the server has for every tile, and what it was asked for.
    let picture = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let serve = |png: Option<&str>| *picture.lock().expect("lock") = png.map(str::to_owned);
    let server = runtime.block_on(async {
        let server = one_user().await;
        let (picture, asked) = (Arc::clone(&picture), Arc::clone(&asked));
        let answer = move |request: &wiremock::Request| {
            let query = request.url.query().unwrap_or_default();
            asked.lock().expect("lock").push(format!("{}?{query}", request.url.path()));
            // The picture tells how it was asked for.
            picture.lock().expect("lock").as_ref().map_or(ResponseTemplate::new(502), |png| {
                ResponseTemplate::new(200).set_body_raw(format!("{png} {query}"), "image/png")
            })
        };
        Mock::given(path_regex("^/api/map/tiles/")).respond_with(answer).mount(&server).await;
        server
    });
    let directory = tempfile::tempdir().expect("temp dir");
    let (library, events) = open(&paths(&directory), &MemorySecrets::default());
    library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    wait_for(&events, |event| *event == Event::RefreshFinished);

    // As an earlier release kept the tiles of OpenStreetMap.
    let tiles = paths(&directory).cache.join("media/tiles");
    std::fs::create_dir_all(tiles.join("3/2")).expect("a directory");
    std::fs::write(tiles.join("3/2/1.png"), "of OpenStreetMap").expect("an old tile");

    let kept = tiles.join("dark-en-1/3/2/1.png");
    let grow_old = || {
        let file = std::fs::File::options().append(true).open(&kept).expect("the tile is kept");
        file.set_modified(SystemTime::now() - Duration::from_secs(2 * 24 * 3600)).expect("time");
    };
    let url = library.map_tiles_url("en", false).expect("tiles");
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    let fetch = |url: String| {
        runtime.block_on(async {
            let response = reqwest::get(url).await.expect("the proxy answers");
            let mime = response.headers().get(reqwest::header::CONTENT_TYPE).cloned();
            let mime = mime.and_then(|mime| mime.to_str().map(str::to_owned).ok());
            (response.status().as_u16(), mime, response.text().await.expect("body"))
        })
    };
    let shown = |png: &str| (200, Some("image/png".to_owned()), png.to_owned());
    let tile = || fetch(format!("{url}3/2/1.png"));

    serve(Some("first"));
    assert_eq!(tile(), shown("first theme=dark&language=en&scale=1"));
    serve(Some("second"));
    assert_eq!(tile(), shown("first theme=dark&language=en&scale=1"), "the server is not asked again on the same day");
    assert_eq!(*asked.lock().expect("lock"), ["/api/map/tiles/3/2/1?theme=dark&language=en&scale=1"]);

    // Each language and scale has tiles of its own.
    for (language, is_double, query) in [
        ("de", false, "theme=dark&language=de&scale=1"),
        ("en", true, "theme=dark&language=en&scale=2"),
        ("de", true, "theme=dark&language=de&scale=2"),
    ] {
        let url = library.map_tiles_url(language, is_double).expect("tiles");
        assert_eq!(fetch(format!("{url}3/2/1.png")), shown(&format!("second {query}")));
    }

    // Shown at once and replaced behind it.
    grow_old();
    assert_eq!(tile(), shown("first theme=dark&language=en&scale=1"));
    let second = shown("second theme=dark&language=en&scale=1");
    let deadline = Instant::now() + Duration::from_secs(30);
    while tile() != second {
        assert!(Instant::now() < deadline, "the old tile is never replaced");
        std::thread::sleep(Duration::from_millis(10));
    }

    for path in ["3/8/0.png", "20/0/0.png", "3/2/1", "3/2/1.jpg", "3/2", "3/2/1.png/x"] {
        assert_eq!(fetch(format!("{url}{path}")).0, 404, "{path}");
    }
    assert_eq!(fetch(format!("{}3/2/1.png", url.replacen("/dark-en-1/", "/", 1))).0, 404, "of no style");
    let stranger = url.replacen("/tiles/", "0/tiles/", 1);
    assert_eq!(fetch(format!("{stranger}3/2/1.png")).0, 404);

    serve(None);
    grow_old();
    assert_eq!(tile(), second);
    assert_eq!(tile(), second, "a server out of reach takes nothing away");
    assert_eq!(fetch(format!("{url}3/2/2.png")).0, 502, "never seen");

    serve(Some("third"));
    library.sign_out().expect("sign out");
    assert!(!tiles.exists());
    assert_eq!(tile().0, 502);
    assert!(!tiles.exists());
    assert!(matches!(library.map_tiles_url("en", false), Err(Error::SignedOut)));
}

/// As [`one_user`], but the server holds back its answer at `address` until the sender is dropped; the receiver tells
/// when it was asked for one.
pub(super) async fn holding_back(address: String, answer: ResponseTemplate) -> (MockServer, Receiver<()>, Sender<()>) {
    let server = one_user().await;
    let (ask, asked) = channel();
    let (go, gone) = channel::<()>();
    let gone = Mutex::new(gone);
    let hold = move |_: &wiremock::Request| {
        let _ = ask.send(());
        let _ = gone.lock().expect("lock").recv();
        answer.clone()
    };
    Mock::given(path(address)).respond_with(hold).with_priority(1).mount(&server).await;
    (server, asked, go)
}

/// An Elea server of one user, whose library holds one asset. It is not one of those `MockServer::start` lends to one test
/// after another: a library still syncs after its test, and would ask the server of the next one.
pub(super) async fn one_user() -> MockServer {
    let server = MockServer::builder().start().await;
    let id = Uuid::now_v7();
    let answers = [
        ("auth/device", json!({ "deviceId": id, "token": "token" })),
        ("me", json!({ "id": id, "username": "anna", "name": "Anna", "isAdmin": true, "personalLibraryId": id })),
        ("server", json!({ "version": "0.1.0", "needsSetup": false, "passkeys": true, "editing": 1 })),
        ("me/notices", json!({ "notices": [], "unseen": 0, "alerts": [], "hasMore": false })),
        ("me/notice-settings", json!({ "trashed": true })),
        ("me/contribution-rules", json!({ "rules": [] })),
        ("presets", json!([])),
        ("libraries/shared/invitations", json!([])),
        (
            "sync",
            json!({
                "users": [], "libraries": [{ "id": id, "kind": "personal", "name": null, "members": [] }], "stacks": [],
                "assets": [{
                    "id": ASSET, "libraryId": id, "contributorId": id, "kind": "image", "capture": null, "place": null,
                    "width": 400, "height": 300, "durationMs": null, "livePhoto": false, "cameraPhoto": true,
                    "favourite": false, "archived": false, "caption": null, "trashedAt": null, "trashedBy": null,
                    "display": "processed", "primaryResourceId": id, "stackId": null, "thumbhash": null,
                    "createdAt": "2026-12-20T10:00:00Z", "resources": [],
                }],
                "albums": [], "albumAssets": [], "tombstones": [], "cursor": "1", "hasMore": false, "trashDays": 30,
            }),
        ),
    ];
    for (address, answer) in answers {
        Mock::given(path(format!("/api/{address}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&server)
            .await;
    }
    server
}

#[test]
fn what_arrives_after_someone_else_signed_in_is_not_kept() {
    type Fetch = fn(&Library) -> Result<(), Error>;
    let png = || ResponseTemplate::new(200).set_body_raw("png", "image/png");
    let found = json!({ "assets": [], "total": 0 });
    let cases: [(String, ResponseTemplate, Fetch); 3] = [
        (format!("/api/assets/{ASSET}/thumbnail"), png(), |library| {
            library.image(library.timeline(&Scope::Library)?[0].key, ImageSize::Regular).map(drop)
        }),
        ("/api/map/tiles/3/2/1".to_owned(), png(), |library| {
            let url = format!("{}3/2/1.png", library.map_tiles_url("en", false)?);
            let answer = tokio::runtime::Runtime::new()?.block_on(reqwest::get(url)).expect("the proxy answers");
            assert_eq!(answer.status().as_u16(), 502);
            Err(Error::SignedOut)
        }),
        ("/api/search".to_owned(), ResponseTemplate::new(200).set_body_json(found), |library| {
            library.search("snow", "en").map(drop)
        }),
    ];
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    for (address, answer, fetch) in cases {
        let (server, asked, go) = runtime.block_on(holding_back(address.clone(), answer.clone()));
        let (next, ..) = runtime.block_on(holding_back(String::new(), answer));
        let directory = tempfile::tempdir().expect("temp dir");
        let (library, events) = open(&paths(&directory), &MemorySecrets::default());
        let sign_in = |server: &MockServer| {
            library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
            wait_for(&events, |event| *event == Event::RefreshFinished);
        };
        sign_in(&server);
        std::thread::scope(|scope| {
            let fetching = scope.spawn(|| fetch(&library));
            asked.recv_timeout(Duration::from_secs(10)).expect("on its way");
            sign_in(&next);
            drop(go);
            let fetched = fetching.join().expect("no panic");
            assert!(matches!(fetched, Err(Error::SignedOut)), "{address}: {fetched:?}");
        });
        let cache = paths(&directory).cache.join("media");
        assert_eq!(std::fs::read_dir(&cache).expect("the cache").count(), 0, "{address}");
    }
}

#[test]
fn a_page_in_place_of_a_tile_is_none() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let tile = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(path("/api/map/tiles/3/2/1"))
            .respond_with(ResponseTemplate::new(200).set_body_raw("<p>Sign in to the network", "text/html"))
            .mount(&server)
            .await;
        let base = elea_immich::parse_server_address(&server.uri()).expect("address");
        let client = Client::new(base, "token").expect("client");
        client.map_tile(Tile { style: Style::new("en", false), z: 3, x: 2, y: 1 }).await
    });
    assert!(matches!(tile, Err(EleaError::Malformed(_))), "{tile:?}");
}

#[test]
fn a_motion_photo_is_a_live_photo_and_plays_its_clip() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let (motion, clip) = server.upload_motion_photo(&anna, 1);
    let still = server.upload(&anna, 2);
    let (library, _events, _directory, _secrets) = signed_in(&server, &anna, 2);
    library.set_video_codecs("h264,aac");

    let key = key_of(&library, &Scope::Library, motion);
    let url = library.live_video_url(key).expect("a lookup").expect("a motion video");
    let body = server.runtime.block_on(async {
        let response = reqwest::Client::new().get(url).send().await.expect("the proxy answers");
        assert_eq!(response.status().as_u16(), 200);
        response.bytes().await.expect("body")
    });
    assert_eq!(body, clip);
    let rows = library.timeline(&Scope::Library).expect("timeline");
    assert_eq!(rows.iter().filter(|row| row.flags & flags::LIVE_PHOTO != 0).count(), 1);
    let still = key_of(&library, &Scope::Library, still);
    assert_eq!(library.live_video_url(still).expect("a lookup"), None);
}

#[test]
fn a_command_resent_after_a_crash_is_applied_once() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![asset] })), 200);
    wait_until(&events, || shown(&library, &Scope::Trash) == set(&[asset]));
    let key = key_of(&library, &Scope::Trash, asset);

    server.stop();
    library.delete_permanently(&[key]).expect("delete");
    wait_until(&events, || queue(&library).held_up.is_some_and(|(kind, _)| kind == ErrorKind::Offline));
    let (change, _) = library.inner.store.next_change().expect("change").expect("a queued change");
    let id = library.inner.store.command_id(change).expect("command id");
    drop(library);

    // The server applied the command, but the answer never arrived.
    server.restart();
    let delete = Command::DeletePermanently(AssetSelection { asset_ids: vec![asset] });
    assert_eq!(server.command_with_id(&anna, id, delete.clone()), 200);
    assert_eq!(server.command(&anna, delete), 404, "a new id is a new command, and the asset is gone");

    let (library, events) = open(&paths(&directory), &secrets);
    while queue(&library).pending > 0 {
        let event = wait_for(&events, |_| true);
        assert!(!matches!(event, Event::ChangeFailed(..)), "{event:?}");
    }
    library.refresh();
    let finished = wait_for(&events, |event| matches!(event, Event::RefreshFinished | Event::RefreshFailed(..)));
    assert_eq!(finished, Event::RefreshFinished);
    assert!(shown(&library, &Scope::Trash).is_empty());
    assert!(server.asset(&anna, asset).is_none());
}

#[test]
fn shows_the_account_signed_out_when_the_server_revokes_the_device() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);

    server.revoke_devices(&anna);
    library.refresh();
    wait_until(&events, || library.account().expect("account").expired);
    library.set_favorite(&[key], true).expect("favourite");
    assert_eq!(queue(&library).pending, 1);
    assert_eq!(shown(&library, &Scope::Library), set(&[asset]), "the local copy stays");

    let account = library.sign_in_elea(&server.url, "anna", PASSWORD, DEVICE).expect("sign in again");
    assert!(!account.expired);
    wait_until(&events, || queue(&library).pending == 0);
    assert!(server.asset(&anna, asset).expect("the asset").favourite);
    assert_eq!(shown(&library, &Scope::Favorites), set(&[asset]));
}

#[test]
fn a_late_answer_to_the_token_before_leaves_the_new_sign_in_alone() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 0);
    let client = || match library.backend().expect("signed in") {
        Backend::Elea(client) => client,
        Backend::Immich(_) => unreachable!("an Elea account"),
    };
    let before = client();
    server.revoke_devices(&anna);
    library.refresh();
    wait_until(&events, || library.account().expect("account").expired);
    library.sign_in_elea(&server.url, "anna", PASSWORD, DEVICE).expect("sign in again");

    let late = server.runtime.block_on(before.me());
    assert!(library.inner.noting(&before, late).is_err());
    assert!(!library.account().expect("account").expired);

    let now = client();
    server.revoke_devices(&anna);
    let refused = server.runtime.block_on(now.me());
    assert!(library.inner.noting(&now, refused).is_err());
    assert!(library.account().expect("account").expired);
}

#[test]
fn undoes_and_reports_an_edit_of_an_asset_someone_trashed() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);

    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![asset] })), 200);
    library.set_favorite(&[key], true).expect("favourite");
    let told = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_)));
    assert!(matches!(told, Event::LeftOut(1)), "{told:?}");
    assert_eq!(queue(&library).pending, 0);
    wait_until(&events, || shown(&library, &Scope::Trash) == set(&[asset]));
    let row = library.timeline(&Scope::Trash).expect("trash").pop().expect("the asset");
    assert_eq!(row.flags & flags::FAVORITE, 0);
    assert!(!server.asset(&anna, asset).expect("the asset").favourite);
}

#[test]
fn shows_both_libraries_once_and_each_on_its_own() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let annas_copy = server.upload(&anna, 7);
    let mine = server.upload(&anna, 8);
    let shared = server.upload(&bob, 7);
    server.move_to(&bob, &[shared], LibraryKind::Shared);

    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);
    assert!(library.has_shared_library().expect("libraries"));
    assert_eq!(shown(&library, &Scope::Library), set(&[mine, shared]), "the personal copy shows once, as shared");
    library.set_library_filter(LibraryFilter::Personal);
    wait_for(&events, |event| *event == Event::Changed);
    assert_eq!(shown(&library, &Scope::Library), set(&[annas_copy, mine]));
    library.set_library_filter(LibraryFilter::Shared);
    assert_eq!(shown(&library, &Scope::Library), set(&[shared]));

    let origin = library.origin(key_of(&library, &Scope::Library, shared)).expect("origin").expect("an origin");
    assert!(origin.shared);
    assert_eq!((origin.library_name.as_deref(), origin.contributor.as_deref()), (Some("Family"), Some("BOB")));
    library.set_library_filter(LibraryFilter::Personal);
    let origin = library.origin(key_of(&library, &Scope::Library, mine)).expect("origin").expect("an origin");
    assert!(!origin.shared);
}

#[test]
fn remembers_the_day_from_its_own_store() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let mine = server.upload_taken(&anna, 1, "2024:12:23 23:30:00");
    let shared = server.upload_taken(&bob, 2, "2022:12:23 00:10:00");
    server.move_to(&bob, &[shared], LibraryKind::Shared);
    // Nobody knows when that was taken.
    server.upload(&anna, 3);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 3);
    server.stop();

    let day = jiff::civil::date(2026, 12, 23);
    let remembered = || -> Vec<(i32, HashSet<String>)> {
        let memories = library.memories_of(day).expect("memories");
        memories.into_iter().map(|memory| (memory.year, shown(&library, &Scope::Memory(memory.id)))).collect()
    };
    assert_eq!(remembered(), [(2024, set(&[mine])), (2022, set(&[shared]))]);
    library.set_library_filter(LibraryFilter::Shared);
    wait_for(&events, |event| *event == Event::Changed);
    assert_eq!(remembered(), [(2022, set(&[shared]))]);

    let today = jiff::ZonedDateTime::now().date();
    assert!(library.memories().expect("memories").iter().all(|memory| memory.year < today.year().into()));
}

#[test]
fn a_dissolved_stack_leaves_the_store() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let burst: Vec<Uuid> = (1..=2).map(|seed| server.upload_burst(&anna, seed, "burst-1")).collect();
    let (client, store, directory) = mirror(&server, &anna);
    let connection = rusqlite::Connection::open(directory.path().join("library.sqlite3")).expect("connection");
    let stacks = || -> Vec<(String, i64)> {
        let mut statement = connection
            .prepare("SELECT s.key_asset_id, (SELECT count(*) FROM assets a WHERE a.stack_id = s.id) FROM stacks s")
            .expect("query");
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).expect("stacks");
        rows.collect::<rusqlite::Result<_>>().expect("stacks")
    };
    sync_all(&server, &client, &store, 2);
    assert_eq!(stacks(), [(burst[0].to_string(), 2)]);

    trash_for_good(&server, &anna, burst[1]);
    sync_all(&server, &client, &store, 2);

    assert_eq!(ids(&store, &Scope::Library), set(&burst[..1]));
    assert_eq!(stacks(), []);
}

/// The keys of a stack's photos with which of them is the key photo, as the library opens it.
fn opened(library: &Library) -> (Vec<i64>, Option<usize>) {
    let rows = library.timeline(&Scope::Library).expect("timeline");
    let [row] = rows[..] else { panic!("one tile, not {}", rows.len()) };
    let members = library.stack(&Scope::Library, row.key).expect("stack");
    assert_eq!(usize::try_from(row.stack), Ok(members.len()));
    (members.iter().map(|member| member.asset.key).collect(), members.iter().position(|member| member.is_key))
}

#[test]
fn a_key_photo_picked_offline_shows_for_everyone_in_the_library() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let burst: Vec<Uuid> = (1..=3).map(|seed| server.upload_burst(&anna, seed, "burst-1")).collect();
    server.move_to(&anna, &burst, LibraryKind::Shared);
    let (theirs, their_events, _their_directory, _their_secrets) = signed_in(&server, &anna, 1);
    let (library, events, directory, secrets) = signed_in(&server, &bob, 1);
    let (photos, key) = opened(&library);
    let ids: Vec<String> = photos.iter().map(|&photo| library.asset_id(photo).expect("id")).collect();
    assert_eq!((ids, key), (burst.iter().map(Uuid::to_string).collect(), Some(0)));

    server.stop();
    library.set_key_photo(photos[2]).expect("pick");
    assert_eq!(opened(&library), (photos.clone(), Some(2)), "shown at once");
    drop((library, events));
    let (library, events) = open(&paths(&directory), &secrets);
    assert_eq!(opened(&library), (photos.clone(), Some(2)), "kept over a restart");
    server.restart();
    library.refresh();
    wait_until(&events, || queue(&library).pending == 0);

    theirs.refresh();
    wait_until(&their_events, || opened(&theirs).1 == Some(2));
    settle(&events);
    assert_eq!(opened(&library), (photos, Some(2)));
}

#[test]
fn a_key_photo_of_a_stack_that_is_gone_is_refused() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let burst: Vec<Uuid> = (1..=2).map(|seed| server.upload_burst(&anna, seed, "burst-1")).collect();
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    server.stop();
    library.set_key_photo(opened(&library).0[1]).expect("pick");
    drop((library, events));
    server.restart();
    trash_for_good(&server, &anna, burst[0]);

    let (library, events) = open(&paths(&directory), &secrets);
    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    assert!(matches!(failed, Event::ChangeFailed(ErrorKind::NotStacked, _)), "{failed:?}");
    library.refresh();
    wait_until(&events, || shown(&library, &Scope::Library) == set(&burst[1..]));
    assert_eq!(opened(&library), (vec![], None), "alone it is no stack");
    assert_eq!(queue(&library).pending, 0);
}

/// The average of the red channel.
fn red(image: &crate::Image) -> u64 {
    let (pixels, _) = image.pixels.as_chunks::<4>();
    let count = u64::try_from(pixels.len()).expect("a count");
    pixels.iter().map(|pixel| u64::from(pixel[0])).sum::<u64>() / count.max(1)
}

#[test]
fn shows_a_new_rendition_once_the_server_made_it() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_to(&anna, 10, "photo", "cloud-1");
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    let version = || library.timeline(&Scope::Library).expect("timeline")[0].version;
    // The files come before their hash: a version from in between changes without a new rendition.
    wait_until(&events, || version() != rendition_version(None));
    let made = version();
    assert_eq!(library.version(key).expect("version"), made);
    assert_eq!(library.version(-1).expect("version"), 0);
    for size in [ImageSize::Regular, ImageSize::Full] {
        assert!(red(&library.image(key, size).expect("cached").image) < 64);
    }

    assert_eq!(server.upload_to(&anna, 250, "fullSizePhoto", "cloud-1"), asset);
    wait_until(&events, || version() != made);

    for size in [ImageSize::Regular, ImageSize::Full] {
        let edited = library.image(key, size).expect("the edit");
        assert!(red(&edited.image) > 192, "{size:?}");
        assert_eq!(edited.version, version());
    }
}

/// `contributor`'s new photos, moved into the shared library.
fn contributed(server: &TestServer, contributor: &User, seeds: std::ops::Range<u8>) -> Vec<Uuid> {
    let ids: Vec<Uuid> = seeds.map(|seed| server.upload(contributor, seed)).collect();
    server.move_to(contributor, &ids, LibraryKind::Shared);
    ids
}

fn trash(server: &TestServer, user: &User, ids: &[Uuid]) {
    assert_eq!(server.command(user, Command::Trash(AssetSelection { asset_ids: ids.to_vec() })), 200);
}

/// How many notices of others are not seen. Alerts are left out: the disk the tests run on may be one.
fn unseen(library: &Library) -> usize {
    notices(library).entries.iter().filter(|notice| !notice.seen).count()
}

fn notices(library: &Library) -> crate::Notices {
    library.notices().expect("notices")
}

fn ids_of(library: &Library, keys: &[i64]) -> HashSet<String> {
    keys.iter().map(|&key| library.asset_id(key).expect("id")).collect()
}

#[test]
fn tells_the_contributor_when_another_member_trashes_their_photos() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let annas = contributed(&server, &anna, 1..4);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 3);
    wait_until(&events, || notices(&library).trashed == Some(true));
    assert_eq!(notices(&library).entries, Vec::new());

    trash(&server, &bob, &annas[..2]);

    wait_until(&events, || unseen(&library) == 1);
    let notice = notices(&library).entries.pop().expect("a notice");
    assert_eq!(notice.trashed_by, ["BOB"]);
    assert_eq!((notice.count, notice.deleted, notice.seen), (2, 0, false));
    assert_eq!(ids_of(&library, &notice.trashed), set(&annas[..2]));
    assert_eq!(ids_of(&library, &notice.previews), set(&annas[..2]));
    let scope = Scope::Notice(notice.id.clone());
    assert_eq!(shown(&library, &scope), set(&annas[..2]));
    assert_eq!(shown(&library, &Scope::Notice(Uuid::now_v7().to_string())), HashSet::new(), "an unknown notice");

    library.restore(&[key_of(&library, &scope, annas[0])]).expect("restore");
    assert_eq!(shown(&library, &scope), set(&annas[1..2]), "restored at once");
    assert_eq!(ids_of(&library, &notices(&library).entries[0].trashed), set(&annas[1..2]));
    wait_until(&events, || server.notices(&anna).notices[0].asset_ids == annas[1..2]);

    library.mark_notice_seen(&notice.id).expect("seen");
    assert_eq!(unseen(&library), 0);
    assert!(notices(&library).entries[0].seen);
    assert!(server.notices(&anna).notices[0].seen_at.is_some());

    trash(&server, &bob, &annas[2..]);
    wait_until(&events, || unseen(&library) == 1);
    let both = notices(&library).entries;
    assert_eq!(both.len(), 2, "a seen notice takes no more");
    assert_eq!(ids_of(&library, &both[0].trashed), set(&annas[2..]));
    assert_eq!(both[1].id, notice.id);
}

#[test]
fn marking_a_notice_seen_needs_one_of_the_users_notices() {
    let server = TestServer::start();
    let directory = tempfile::tempdir().expect("temp dir");
    let (library, _events) = open(&paths(&directory), &MemorySecrets::default());
    assert_eq!(library.notices().expect("notices"), crate::Notices::default());
    assert_eq!(library.mark_notice_seen(&Uuid::now_v7().to_string()).expect_err("signed out").kind(), ErrorKind::Other);
    assert!(matches!(library.set_trash_notices(false), Err(crate::Error::SignedOut)));

    library.sign_in_elea(&server.url, "anna", PASSWORD, DEVICE).expect("sign in");
    assert!(matches!(library.mark_notice_seen("not a notice"), Err(crate::Error::UnknownNotice)));
    let refused = library.mark_notice_seen(&Uuid::now_v7().to_string()).expect_err("not hers");
    assert_eq!(refused.kind(), ErrorKind::Other);
    assert!(refused.to_string().contains("notice_not_found"), "{refused}");
}

/// The alert that the device is silent.
fn silence_of(library: &Library, device: Uuid) -> Option<crate::Alert> {
    let of_device = |alert: &crate::Alert| matches!(&alert.about, crate::AlertSubject::SilentDevice { device_id, .. } if *device_id == device.to_string());
    notices(library).alerts.into_iter().find(of_device)
}

#[test]
fn tells_of_a_device_that_stopped_backing_up_until_it_is_no_longer_used() {
    let server = TestServer::start();
    let bob = server.add_user("bob");
    server.upload(&bob, 1);
    let phone = server.silence_device(&bob, "Pixel");
    let (library, events, _directory, _secrets) = signed_in(&server, &bob, 1);
    wait_until(&events, || silence_of(&library, phone).is_some());

    let alert = silence_of(&library, phone).expect("an alert");
    assert_eq!((alert.created_at, alert.seen, notices(&library).unseen), (1_797_760_800, false, 1));
    library.mark_notice_seen(&alert.id).expect("seen");
    assert_eq!(notices(&library).unseen, 0);
    assert!(silence_of(&library, phone).expect("still silent").seen);
    library.refresh();
    settle(&events);
    assert!(silence_of(&library, phone).expect("still silent").seen, "the server knows");

    library.retire_device(&phone.to_string()).expect("no longer used");
    assert_eq!(notices(&library).alerts, []);
    assert!(matches!(library.retire_device("not a device"), Err(Error::UnknownNotice)));
}

#[test]
fn an_alert_solved_meanwhile_goes_when_the_user_answers_it() {
    let server = TestServer::start();
    let bob = server.add_user("bob");
    server.upload(&bob, 1);
    let phone = server.silence_device(&bob, "Pixel");
    let (library, events, _directory, _secrets) = signed_in(&server, &bob, 1);
    wait_until(&events, || silence_of(&library, phone).is_some());
    settle(&events);
    let alert = silence_of(&library, phone).expect("an alert");

    server.solve_alerts();
    library.mark_notice_seen(&alert.id).expect("nothing left to see");
    assert_eq!(notices(&library).alerts, []);
    assert_eq!(library.mark_notice_seen(&alert.id).expect_err("unknown by now").kind(), ErrorKind::Other);

    // It was signed out on another device.
    library.retire_device(&Uuid::now_v7().to_string()).expect("not used either way");
}

#[test]
fn turns_trash_notices_off_and_on_for_every_client_of_the_user() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let annas = contributed(&server, &anna, 1..4);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 3);
    trash(&server, &bob, &annas[..1]);
    wait_until(&events, || unseen(&library) == 1);

    library.set_trash_notices(false).expect("off");

    let off = notices(&library);
    assert_eq!((off.trashed, unseen(&library)), (Some(false), 0), "off marks the open one seen");
    assert!(server.notices(&anna).notices[0].seen_at.is_some());
    trash(&server, &bob, &annas[1..2]);
    settle(&events);
    assert_eq!(notices(&library).entries.len(), 1, "nothing recorded while off");

    server.set_notice_settings(&anna, elea_protocol::NoticeSettings { trashed: true });
    wait_until(&events, || notices(&library).trashed == Some(true));
    trash(&server, &bob, &annas[2..]);
    wait_until(&events, || unseen(&library) == 1);
    assert_eq!(ids_of(&library, &notices(&library).entries[0].trashed), set(&annas[2..]));

    library.sign_out().expect("sign out");
    assert_eq!(notices(&library), crate::Notices::default());
}

#[test]
fn reports_smart_search_unavailable_while_the_server_has_no_model() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    server.upload(&anna, 1);
    let (library, _events, _directory, _secrets) = signed_in(&server, &anna, 1);

    let query = "a dog on the beach";
    let failed = library.search(query, "en").expect_err("no model");
    assert_eq!(failed.kind(), ErrorKind::SearchUnavailable);
    assert_eq!(shown(&library, &Scope::Search(query.to_owned())), HashSet::new());
}

/// What of the user's timeline is in the shared library, or in their personal one.
fn within(library: &Library, filter: LibraryFilter) -> HashSet<String> {
    let before = library.library_filter();
    library.set_library_filter(filter);
    let shown = shown(library, &Scope::Library);
    library.set_library_filter(before);
    shown
}

#[test]
fn a_move_made_offline_reaches_the_server_after_a_restart() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    let shared = server.share(&anna, &[&bob]).id;
    let mine = server.upload(&anna, 1);
    let ours = contributed(&server, &anna, 2..3)[0];
    let (library, events, directory, secrets) = signed_in(&server, &anna, 2);
    let keys = [mine, ours].map(|id| key_of(&library, &Scope::Library, id));

    server.stop();
    assert_eq!(library.move_to_library(&keys, true).expect("move").keys, keys[..1]);
    assert_eq!(library.move_to_library(&keys[1..], false).expect("move back").keys, keys[1..]);
    assert_eq!(within(&library, LibraryFilter::Shared), set(&[mine]), "shown at once");
    wait_until(&events, || queue(&library).held_up.is_some_and(|(kind, _)| kind == ErrorKind::Offline));
    drop(library);

    let (library, events) = open(&paths(&directory), &secrets);
    assert_eq!(within(&library, LibraryFilter::Shared), set(&[mine]), "kept over a restart");
    assert_eq!(queue(&library).pending, 2);
    server.restart();
    library.refresh();
    while queue(&library).pending > 0 {
        let event = wait_for(&events, |_| true);
        assert!(!matches!(event, Event::ChangeFailed(..)), "{event:?}");
    }

    assert_eq!(server.asset(&bob, mine).expect("bob sees it").library_id, shared);
    assert!(server.asset(&bob, ours).is_none(), "bob does not see it any more");
    settle(&events);
    assert_eq!(within(&library, LibraryFilter::Shared), set(&[mine]));
    assert_eq!(within(&library, LibraryFilter::Personal), set(&[ours]));
    assert_eq!([mine, ours].map(|id| key_of(&library, &Scope::Library, id)), keys, "the same assets as before");
}

#[test]
fn a_move_of_what_others_added_is_refused_and_one_leaves_out_what_was_trashed_since() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let annas = contributed(&server, &anna, 1..3);
    let bobs = contributed(&server, &bob, 3..4)[0];
    let (library, events, directory, secrets) = signed_in(&server, &anna, 3);
    let keys = [annas[0], annas[1], bobs].map(|id| key_of(&library, &Scope::Library, id));
    let place = library.whereabouts(&keys).expect("whereabouts");
    assert_eq!((place.personal, place.shared, place.others), (false, true, true));
    let refused = library.move_to_library(&keys, false).expect_err("one is bob's");
    assert_eq!((refused.kind(), queue(&library).pending), (ErrorKind::Unmovable, 0));

    // Bob puts one in the trash before the move arrives.
    quit(library, &events);
    trash(&server, &bob, &annas[..1]);
    server.stop();
    let (library, events) = open(&paths(&directory), &secrets);
    library.move_to_library(&keys[..2], false).expect("move");
    assert_eq!(within(&library, LibraryFilter::Personal), set(&annas));
    server.restart();
    library.refresh();

    wait_for(&events, |event| matches!(event, Event::LeftOut(1)));
    settle(&events);
    assert_eq!(within(&library, LibraryFilter::Personal), set(&annas[1..]));
    assert_eq!(within(&library, LibraryFilter::Shared), set(&[bobs]));
    assert_eq!(shown(&library, &Scope::Trash), set(&annas[..1]));
}

#[test]
fn a_move_into_a_library_the_user_left_is_undone() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let bob = server.add_user("bob");
    server.share(&anna, &[&bob]);
    let mine = server.upload(&bob, 1);
    let (library, events, directory, secrets) = signed_in(&server, &bob, 1);
    let key = key_of(&library, &Scope::Library, mine);
    quit(library, &events);
    server.leave(&bob, LeaveKeep::Mine);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.move_to_library(&[key], true).expect("move");
    server.restart();
    library.refresh();

    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    assert!(matches!(failed, Event::ChangeFailed(ErrorKind::NotMember, _)), "{failed:?}");
    settle(&events);
    assert_eq!(within(&library, LibraryFilter::Personal), set(&[mine]));
    let refused = library.move_to_library(&[key], true).expect_err("no shared library");
    assert_eq!(refused.kind(), ErrorKind::NotMember);
}

#[test]
fn shows_the_people_the_server_found_also_without_it() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let (first, second) = (server.upload(&anna, 1), server.upload(&anna, 2));
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);
    let [ada, unnamed] = server.find_people(&anna, false, &[(Some("Ada"), &[first, second]), (None, &[second])])[..]
    else {
        panic!("two people")
    };
    library.refresh();
    wait_until(&events, || library.people().expect("people").len() == 2);

    let people = library.people().expect("people");
    assert_eq!([&people[0].id, &people[1].id], [&ada.to_string(), &unnamed.to_string()]);
    assert_eq!((people[0].name.as_str(), people[0].count, people[0].hidden), ("Ada", 2, false));
    assert_eq!(shown(&library, &Scope::Person(ada.to_string())), set(&[first, second]));
    let faces = library.faces(key_of(&library, &Scope::Library, first)).expect("faces").faces;
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].person.as_ref().map(|person| person.id.clone()), Some(ada.to_string()));

    // The server cuts the face out of a preview it may still be making.
    let cover = people[0].cover.clone().expect("a cover");
    let started = Instant::now();
    let face = loop {
        match library.face(&cover) {
            Ok(face) => break face,
            Err(error) => assert!(started.elapsed() < Duration::from_secs(60), "{error}"),
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!((face.width, face.height), (256, 256));
    server.stop();
    assert_eq!(library.face(&cover).expect("kept for offline").width, 256);
    assert!(matches!(library.face(&faces[0].id), Ok(_) | Err(Error::Elea(EleaError::Network(_)))));
    assert!(library.face("not an id").is_err());
}

/// The people as they are listed, by name with the number of their photos.
fn named(library: &Library) -> Vec<(String, u32)> {
    library.people().expect("people").into_iter().map(|person| (person.name, person.count)).collect()
}

#[test]
fn decisions_about_people_made_offline_reach_the_server_in_order() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let assets: Vec<Uuid> = (1..=4).map(|seed| server.upload(&anna, seed)).collect();
    let found = [(Some("Ada"), &assets[..2]), (Some("Bea"), &assets[2..3]), (None, &assets[3..])];
    let people: Vec<String> = server.find_people(&anna, false, &found).iter().map(Uuid::to_string).collect();
    let [ada, bea, unnamed] = &people[..] else { panic!("three people") };
    let (library, events, directory, secrets) = signed_in(&server, &anna, 4);
    let keys: Vec<i64> = assets.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    assert_eq!(named(&library).len(), 3);
    drop((library, events));
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let photos = |person: &str, keys: &[i64]| FaceChoice::Photos { person: person.to_owned(), keys: keys.to_vec() };
    library.create_person(&photos(ada, &keys[..1]), "Cleo").expect("somebody else");
    let undo = library.merge_people(bea, std::slice::from_ref(unnamed)).expect("the same");
    let apart = library.keep_people_apart(ada, bea).expect("two people");
    assert_ne!(apart, "");
    library.rename_person(ada, "Adele").expect("rename");
    library.hide_person(ada, true).expect("hide");
    library.reject_faces(bea, &photos(bea, &keys[3..])).expect("not her");
    let shown = [("Bea".to_owned(), 1), ("Cleo".to_owned(), 1), ("Adele".to_owned(), 1)];
    let mut listed = named(&library);
    listed.sort();
    let mut expected = shown.to_vec();
    expected.sort();
    assert_eq!(listed, expected);

    server.restart();
    library.refresh();
    wait_until(&events, || queue(&library).pending == 0);
    settle(&events);
    let (client, store, _elsewhere) = mirror(&server, &anna);
    sync_all(&server, &client, &store, 100);
    let summary = |people: Vec<crate::PersonSummary>| -> HashSet<_> {
        people.into_iter().map(|person| (person.id, person.name, person.count, person.hidden)).collect()
    };
    assert_eq!(summary(library.people().expect("people")), summary(store.people(LibraryFilter::All).expect("people")));

    // The rejection came later and stays; the merge is taken back.
    library.undo_people_edit(&undo).expect("undo");
    wait_until(&events, || queue(&library).pending == 0);
    settle(&events);
    sync_all(&server, &client, &store, 100);
    assert_eq!(summary(library.people().expect("people")), summary(store.people(LibraryFilter::All).expect("people")));
    assert!(matches!(library.undo_people_edit("[1]"), Err(Error::Unsupported)));
}

#[test]
fn a_decision_about_a_person_merged_elsewhere_is_undone_and_reported() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let (first, second) = (server.upload(&anna, 1), server.upload(&anna, 2));
    let people = server.find_people(&anna, false, &[(Some("Ada"), &[first]), (Some("Bea"), &[second])]);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 2);
    quit(library, &events);
    let merge = Command::MergePeople(PeopleMerge { person_id: people[0], other_ids: vec![people[1]] });
    assert_eq!(server.command(&anna, merge), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.rename_person(&people[1].to_string(), "Beate").expect("rename");
    assert!(named(&library).contains(&("Beate".to_owned(), 1)));
    server.restart();
    library.refresh();
    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    assert!(matches!(failed, Event::ChangeFailed(ErrorKind::PersonGone, _)), "{failed:?}");
    settle(&events);
    assert_eq!(named(&library), [("Ada".to_owned(), 2)]);
}

const FRAME: FacePlace = FacePlace { left: 0.25, top: 0.25, width: 0.25, height: 0.5 };

/// The faces in an asset by the names of who they show, with where they are.
fn framed(library: &Library, key: i64) -> Vec<(String, FacePlace)> {
    let faces = library.faces(key).expect("faces").faces;
    faces.into_iter().map(|face| (face.person.map(|person| person.name).unwrap_or_default(), face.place)).collect()
}

/// Waits until every change is with the server and all is quiet, and returns the events until then.
pub(super) fn sent(library: &Library, events: &Receiver<Event>) -> Vec<Event> {
    let mut seen = Vec::new();
    while queue(library).pending > 0 {
        seen.push(wait_for(events, |_| true));
    }
    seen.extend(settle(events));
    seen
}

#[test]
fn a_face_drawn_offline_reaches_the_server_and_everyone_else() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    server.wait_for_picture(&anna, asset);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    // Cut out of the photo, which is here, until the server can do it.
    library.image(key, ImageSize::Full).expect("the picture");
    quit(library, &events);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.add_face(key, FRAME, None, Whose::New("Ada".to_owned())).expect("a face");
    assert_eq!(framed(&library, key), [("Ada".to_owned(), FRAME)]);
    let face = library.faces(key).expect("faces").faces.remove(0);
    assert!(face.drawn);
    assert_eq!(library.face(&face.id).expect("cut out here").width, 256);
    let taken = library.add_face(key, FRAME, None, Whose::New("Bea".to_owned())).expect_err("somebody is there");
    assert_eq!(taken.kind(), ErrorKind::PlaceTaken);

    server.restart();
    library.refresh();
    sent(&library, &events);
    let (client, store, _elsewhere) = mirror(&server, &anna);
    sync_all(&server, &client, &store, 100);
    let there = |store: &Store| store.faces_in(store.timeline(&Scope::Library, LibraryFilter::All, 0)?[0].key);
    let brought = there(&store).expect("faces").faces.remove(0);
    assert_eq!((&brought.id, &brought.person, brought.place), (&face.id, &face.person, FRAME));
    assert_eq!(library.details(key).expect("details").drawn, std::slice::from_ref(&face.id));
    let started = Instant::now();
    while let Err(error) = library.face(&face.id) {
        assert!(started.elapsed() < Duration::from_secs(60), "{error}");
        std::thread::sleep(Duration::from_millis(100));
    }

    let moved = FacePlace { left: 0.5, ..FRAME };
    let before = library.face_version(&face.id).expect("version");
    let undo = library.move_face(&face.id, moved, None).expect("move");
    assert_ne!(library.face_version(&face.id).expect("version"), before);
    sent(&library, &events);
    assert_eq!(framed(&library, key), [("Ada".to_owned(), moved)]);
    library.undo_people_edit(&undo).expect("undo");
    sent(&library, &events);
    assert_eq!(framed(&library, key), [("Ada".to_owned(), FRAME)]);

    let undo = library.dismiss_face(&face.id).expect("no face");
    sent(&library, &events);
    sync_all(&server, &client, &store, 100);
    assert_eq!((framed(&library, key), there(&store).expect("faces").faces), (vec![], vec![]));
    library.undo_people_edit(&undo).expect("undo");
    sent(&library, &events);
    sync_all(&server, &client, &store, 100);
    assert_eq!(framed(&library, key), [("Ada".to_owned(), FRAME)]);
    assert_eq!(there(&store).expect("faces").faces.len(), 1);
}

#[test]
fn a_face_drawn_in_a_photo_turned_meanwhile_is_undone_and_reported_once() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    quit(library, &events);
    let turn = Command::TurnPhotos(PhotoTurn { asset_ids: vec![asset], quarter_turns: 1 });
    assert_eq!(server.command(&anna, turn), 200);
    drawn(&server, &anna, asset);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.add_face(key, FRAME, None, Whose::New("Ada".to_owned())).expect("a face");
    server.restart();
    library.refresh();
    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    assert!(matches!(failed, Event::ChangeFailed(ErrorKind::PictureChanged, _)), "{failed:?}");
    wait_until(&events, || library.faces(key).expect("faces").geometry.is_some());
    let rest = sent(&library, &events);
    assert!(!rest.iter().any(|event| matches!(event, Event::ChangeFailed(..))), "whose it is goes along: {rest:?}");
    assert_eq!((framed(&library, key), queue(&library).pending), (vec![], 0));
    assert_eq!(named(&library), []);

    let stale = library.add_face(key, FRAME, None, Whose::New("Ada".to_owned())).expect_err("the picture before");
    assert_eq!(stale.kind(), ErrorKind::PictureChanged);
    let geometry = library.faces(key).expect("faces").geometry;
    library.add_face(key, FRAME, geometry.as_deref(), Whose::New("Ada".to_owned())).expect("in what it shows now");
    sent(&library, &events);
    let shown = framed(&library, key);
    let [(name, place)] = &shown[..] else { panic!("one face: {shown:?}") };
    // The server keeps places in the file, so they come back turned there and back again.
    let distance = (place.left - FRAME.left).abs() + (place.width - FRAME.width).abs();
    assert!(name == "Ada" && distance < 1e-6, "{shown:?}");
}

#[test]
fn a_frame_in_a_photo_someone_trashed_is_undone_and_reported() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload(&anna, 1);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    quit(library, &events);
    trash_for_good(&server, &anna, asset);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.add_face(key, FRAME, None, Whose::New("Ada".to_owned())).expect("a face");
    server.restart();
    library.refresh();
    wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    sent(&library, &events);
    assert_eq!((queue(&library).pending, named(&library)), (0, vec![]));
    let gone = library.add_face(key, FRAME, None, Whose::New("Ada".to_owned())).expect_err("no photo");
    assert!(matches!(gone, Error::UnknownAsset), "{gone:?}");
    assert!(matches!(library.move_face("not an id", FRAME, None), Err(Error::UnknownFace)));
}

#[test]
fn the_server_asks_only_what_was_not_answered() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let (first, second) = (server.upload(&anna, 1), server.upload(&anna, 2));
    let people = server.find_people(&anna, false, &[(Some("Ada"), &[first]), (None, &[second]), (None, &[first])]);
    server.suggest(people[0], second, people[2]);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);

    let status = library.people_status().expect("status");
    assert_eq!((status.enabled, status.admin, status.suggestions), (false, true, 2));
    let asked = library.people_suggestions().expect("suggestions");
    let ([faces], [pair]) = (&asked.faces[..], &asked.alike[..]) else { panic!("{asked:?}") };
    assert_eq!((faces.person.name.as_str(), faces.person.count, faces.count), ("Ada", 1, 1));
    let ids: HashSet<&str> = [pair.one.id.as_str(), pair.other.id.as_str()].into();
    assert_eq!(ids, [people[0].to_string().as_str(), people[2].to_string().as_str()].into());
    let key = key_of(&library, &Scope::Library, second);
    let [suggestion] = &library.details(key).expect("details").suggestions[..] else { panic!("one suggestion") };
    assert_eq!((suggestion.name.as_str(), &suggestion.face), ("Ada", &faces.faces[0]));

    // While a command waits for the server, what it answers is not asked again.
    server.stop();
    library.reject_faces(&people[0].to_string(), &FaceChoice::Faces(faces.faces.clone())).expect("no");
    library.keep_people_apart(&pair.one.id, &pair.other.id).expect("no");
    assert_eq!(library.people_suggestions().expect_err("offline").kind(), ErrorKind::Offline);
    server.restart();
    let asked = library.people_suggestions().expect("suggestions");
    assert_eq!((asked.faces.len(), asked.alike.len()), (0, 0));
    assert_eq!(library.details(key).expect("details").suggestions, []);
    library.refresh();
    wait_until(&events, || queue(&library).pending == 0);
    assert_eq!(library.people_status().expect("status").suggestions, 0);

    // Someone else's libraries are none of the others' business.
    let bob = server.add_user("bob");
    let (theirs, _events, _directory, _secrets) = signed_in(&server, &bob, 0);
    let status = theirs.people_status().expect("status");
    assert_eq!((status.admin, theirs.people().expect("people").len()), (false, 0));
}

/// The edit of an asset once the server has drawn it.
fn drawn(server: &TestServer, user: &User, id: Uuid) -> PhotoEdit {
    let started = Instant::now();
    loop {
        let edit = server.asset(user, id).and_then(|asset: AssetSummary| asset.edit);
        if let Some(edit) = edit.filter(|edit| edit.state == EditState::Ready) {
            return edit.settings;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "the server draws the photo");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether there is a picture without the edit, and the type of the untouched file.
fn originals(library: &Library, key: i64) -> (bool, Option<String>) {
    let Originals { unedited, untouched, .. } = library.originals(key).expect("the photo");
    (unedited, untouched)
}

/// The colours in the middle of the four quarters of a photo, and its size.
fn quarters(library: &Library, key: i64) -> ([[u8; 3]; 4], (u32, u32)) {
    let image = library.image(key, ImageSize::Full).expect("the photo").image;
    let at = |x: u32, y: u32| {
        let index = usize::try_from((image.height * y / 4 * image.width + image.width * x / 4) * 4).expect("an index");
        [image.pixels[index], image.pixels[index + 1], image.pixels[index + 2]]
    };
    ([at(1, 1), at(3, 1), at(1, 3), at(3, 3)], (image.width, image.height))
}

#[test]
fn an_edit_made_offline_shows_as_the_server_draws_it_and_keeps_light_and_colour() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let light = Adjustments {
        exposure: -0.7,
        even_light: 60.0,
        clarity: 30.0,
        dehaze: 20.0,
        vignette: Vignette { amount: -40.0, midpoint: 20.0, ..Vignette::default() },
        ..Adjustments::default()
    };
    let edit = PhotoEdit { adjustments: light.clone(), ..PhotoEdit::none() };
    let style = EditStyle::exactly(light.clone(), Some("Mine".to_owned()), Adjustments::default());
    let change = PhotoEditChange { asset_id: asset, edit, style: Some(style.clone()), steps: Vec::new() };
    assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
    drawn(&server, &anna, asset);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    // What the editor fetched is enough for all that follows without the server.
    library.editor(key).expect("the editor");
    let before = quarters(&library, key);
    quit(library, &events);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let mut editor = library.editor(key).expect("offline as well");
    editor.turn(1);
    editor.set_ratio(Ratio::Square);
    editor.settle();
    // Too little to see, but the server has to store it with the style it was made in.
    editor.set_amount(Setting::Tint, 1.0);
    let undo = library.save_edit(key, &editor).expect("save").undo;
    assert_eq!(library.edit_summary(key).expect("edit").status, EditStatus::Pending);
    let full = library.image(key, ImageSize::Full).expect("the photo").image;
    assert_eq!(
        library.kept_image(key, ImageSize::Full).expect("in the cache").image,
        full,
        "drawn here of what is kept"
    );
    let (here, size) = quarters(&library, key);
    let shown = [before.0[2], before.0[0], before.0[3], before.0[1]];
    assert_eq!(size, (240, 240));

    server.restart();
    library.refresh();
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let (there, size) = quarters(&library, key);
    assert_eq!(size, (240, 240));
    for (one, other) in here.iter().zip(&there).chain(here.iter().zip(&shown)) {
        assert!(one.iter().zip(other).all(|(one, other)| one.abs_diff(*other) < 8), "{here:?} {there:?} {shown:?}");
    }
    let saved = drawn(&server, &anna, asset);
    assert_eq!((saved.quarter_turns, saved.adjustments), (1, Adjustments { tint: 1.0, ..light.clone() }));
    assert_eq!(saved.crop, CropArea { left: 0.0, top: 0.125, width: 1.0, height: 0.75 });
    let style_there = || server.asset(&anna, asset).and_then(|asset| asset.edit).and_then(|edit| edit.style);
    let tinted = Adjustments { tint: 1.0, ..light.clone() };
    assert_eq!(style_there(), Some(style.clone().with_own_change(&light, &tinted)));

    library.undo_edits(&undo).expect("undo");
    sent(&library, &events);
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    assert_eq!(drawn(&server, &anna, asset), PhotoEdit { adjustments: light, ..PhotoEdit::none() });
    assert_eq!(style_there(), Some(style.clone()));
    assert_eq!(quarters(&library, key), before);

    assert_eq!(originals(&library, key), (true, None));
    let original = library.original(key).expect("the original");
    assert!(original.pixels[0] > before.0[0][0] + 20, "without its light");
    library.reset_edits(&[key]).expect("reset");
    assert_eq!(originals(&library, key), (false, None));
    assert_eq!(library.image(key, ImageSize::Full).expect("the photo").image, original);
    sent(&library, &events);
    assert!(server.asset(&anna, asset).expect("the photo").edit.is_none());
}

#[test]
fn a_perspective_made_offline_shows_as_the_server_draws_it() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    library.editor(key).expect("the editor");
    settle(&events);
    server.stop();

    let mut editor = library.editor(key).expect("offline as well");
    editor.turn(1);
    editor.tilt(Tilt::Vertical, 90.0);
    editor.tilt(Tilt::Horizontal, -40.0);
    library.save_edit(key, &editor).expect("save");
    let (here, size) = quarters(&library, key);
    let map = library.originals(key).expect("the photo").map;
    server.restart();
    library.refresh();
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let (there, drawn_size) = quarters(&library, key);
    assert_eq!(size, drawn_size);
    for (one, other) in here.iter().zip(&there) {
        assert!(one.iter().zip(other).all(|(one, other)| one.abs_diff(*other) < 8), "{here:?} {there:?}");
    }
    // Vertical as it is seen, which is along the photo that was turned.
    let tilt = Perspective { vertical: 40.0, horizontal: 90.0 };
    assert_eq!(drawn(&server, &anna, asset).perspective, Some(tilt));
    assert_eq!(library.originals(key).expect("the photo").map, map);
    let again = library.editor(key).expect("the editor").state();
    assert_eq!((again.tilt, again.unsaved), (Perspective { vertical: 90.0, horizontal: -40.0 }, false));

    library.reset_edits(&[key]).expect("reset");
    sent(&library, &events);
    assert!(server.asset(&anna, asset).expect("the photo").edit.is_none());
}

/// A look that swaps red and blue.
const SWAP: &str = "TITLE \"Swap\"\nLUT_3D_SIZE 2\n0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n";

#[test]
fn styles_are_fitted_as_on_the_server_and_offline_as_well() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let swap = server.import_look(&anna, "Swap.cube", SWAP);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    let mut editor = library.editor(key).expect("the editor");
    editor.set_amount(Setting::Shadows, 12.0);
    library.create_preset(editor.adjustments(), " Lifted ", Some("Mine"), false).expect("a preset");
    let offers = library.offers().expect("offers");
    let ids: Vec<String> = offers.iter().map(crate::Offer::id).collect();
    let lifted = ids.iter().rfind(|id| **id != swap.to_string()).expect("the new preset").clone();
    // Another part of the photo than the whole.
    editor.set_ratio(Ratio::Square);
    editor.turn(1);
    editor.settle();
    editor.set_amount(Setting::Exposure, -0.4);

    let ground = editor.ground();
    let crop = CropArea { left: 0.0, top: 0.125, width: 1.0, height: 0.75 };
    let edit = PhotoEdit { quarter_turns: 1, crop, adjustments: editor.adjustments().clone(), ..PhotoEdit::none() };
    let preset_ids = vec![swap, lifted.parse().expect("an id")];
    let there = server.fitted(&anna, asset, &StylesToFit { edit, looks: true, preset_ids });
    let room = library.darkroom(key).expect("the photo");
    let sitting = library.sitting(key, &ground, &room, 8);
    let here = |library: &Library, id: &str| {
        let fitting = library.fitting(&sitting, id).expect("offers").expect("the offer");
        assert_eq!(fitting.problem, None, "{id}");
        fitting.style.expect("a style").fitted
    };
    assert_eq!(here(&library, "auto"), there.correction);
    assert!(there.looks.len() > 10);
    for (look, fitted) in &there.looks {
        assert_eq!(here(&library, &format!("look:{look}")), *fitted, "{look}");
    }
    for (preset, fitted) in &there.presets {
        assert_eq!(here(&library, &preset.to_string()), *fitted, "{preset}");
    }

    quit(library, &events);
    server.stop();
    let (library, events) = open(&paths(&directory), &secrets);
    assert_eq!(library.offers().expect("offers"), offers);
    assert_eq!(here(&library, &swap.to_string()), there.presets[&swap], "its table was kept");
    let offline = library.sitting(key, &ground, &room, 8);
    let auto = library.fitting(&offline, "auto").expect("offers").expect("the correction");
    assert_eq!(auto.style.expect("a style").fitted, there.correction, "the thumbnail was kept");
    assert_eq!(
        library.create_preset(editor.adjustments(), "Two", None, true).expect_err("offline").kind(),
        ErrorKind::Offline
    );

    let look = library.fitting(&offline, "look:clear").expect("offers").expect("the look").style.expect("a style");
    editor.lay(look.clone(), 100.0);
    editor.set_strength(40.0);
    library.save_edit(key, &editor).expect("save");
    let cached = paths(&directory).cache.join("media");
    std::fs::remove_dir_all(cached.join("previews")).expect("the large pictures go");
    let small = library.kept_image(key, ImageSize::Full).expect("drawn here of the thumbnail").image;
    assert_eq!((small.width, small.height), (240, 240));
    std::fs::remove_dir_all(cached.join("thumbnails")).expect("and the small ones");
    assert!(matches!(library.kept_image(key, ImageSize::Full), Err(Error::NotKept)));
    server.restart();
    library.refresh();
    sent(&library, &events);
    let saved = drawn(&server, &anna, asset);
    let style = server.asset(&anna, asset).and_then(|asset| asset.edit).and_then(|edit| edit.style);
    assert_eq!(style, Some(EditStyle { strength: 40.0, ..look }));
    assert_eq!(saved.adjustments, *editor.adjustments());

    server.delete_preset(&anna, swap);
    library.refresh_presets();
    wait_for(&events, |event| matches!(event, Event::PresetsChanged));
    assert!(library.offers().expect("offers").iter().all(|offer| offer.id() != swap.to_string()));
    library.sign_out().expect("sign out");
    assert_eq!(library.offers().expect("offers").len(), offers.len() - 2);
}

/// What an offer lays over many photos: how it was fitted to the photo it is taken of says nothing about them.
fn offered(library: &Library, key: i64, id: &str, strength: f64) -> EditStyle {
    let ground = library.editor(key).expect("the editor").ground();
    let sitting = library.sitting(key, &ground, &library.darkroom(key).expect("the photo"), 8);
    let style = library.fitting(&sitting, id).expect("offers").expect("the offer").style.expect("a style");
    EditStyle { strength, ..style }
}

#[test]
fn a_style_over_many_photos_is_fitted_to_each_as_on_the_server() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let mut assets = vec![server.upload_quarters(&anna)];
    assets.extend((1..=3).map(|seed| server.upload(&anna, seed * 60)));
    let video = server.upload_video(&anna);
    let swap = server.import_look(&anna, "Swap.cube", SWAP).to_string();
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 5);
    let photos: Vec<i64> = assets.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    let mut keys = photos.clone();
    keys.insert(1, key_of(&library, &Scope::Library, video));
    let lay = |style: &EditStyle| {
        let run = Styling::default();
        let styled = library.style_photos(&keys, style, &run).expect("laid").expect("not stopped");
        assert_eq!((run.done(), &styled.missed[..]), (4, &[][..]));
        styled.edited
    };

    let mut editor = library.editor(photos[0]).expect("the editor");
    editor.set_ratio(Ratio::Square);
    editor.turn(1);
    editor.settle();
    editor.set_amount(Setting::Exposure, -0.4);
    library.save_edit(photos[0], &editor).expect("save");
    let mut editor = library.editor(photos[1]).expect("the editor");
    editor.set_amount(Setting::Shadows, 30.0);
    editor.lay(offered(&library, photos[1], "look:umber", 100.0), 80.0);
    library.save_edit(photos[1], &editor).expect("save");
    let styles = [
        offered(&library, photos[0], "auto", 100.0),
        offered(&library, photos[0], "look:clear", 40.0),
        offered(&library, photos[0], &swap, 60.0),
        EditStyle { exact: true, ..offered(&library, photos[0], &swap, 60.0) },
    ];
    sent(&library, &events);
    // Has what is needed later here.
    let first = lay(&styles[2]);
    library.undo_edits(&first.undo).expect("undo");
    sent(&library, &events);
    let edits = |library: &Library| -> Vec<_> {
        let editors = photos.iter().map(|key| library.editor(*key).expect("the editor"));
        editors.map(|editor| (editor.adjustments().clone(), editor.style())).collect()
    };
    let there = |server: &TestServer| -> Vec<Option<PhotoEdit>> {
        let edit = |id: &Uuid| server.asset(&anna, *id).expect("the asset").edit.map(|edit| edit.settings);
        assets.iter().map(edit).collect()
    };
    let (before, before_there) = (edits(&library), there(&server));

    for style in styles {
        server.stop();
        let edited = lay(&style);
        assert_eq!(edited.count, 4);
        let here = edits(&library);
        let laid = here.iter().map(|(_, laid)| laid.as_ref().expect("a style"));
        assert!(laid.clone().all(|laid| (laid.strength, laid.exact) == (style.strength, style.exact)));
        assert!(style.exact || laid.clone().any(|laid| laid.fitted != here[0].1.as_ref().expect("a style").fitted));
        assert_eq!(laid.map(|laid| laid.own.exposure).collect::<Vec<_>>(), [-0.4, 0.0, 0.0, 0.0]);
        server.restart();
        library.refresh();
        sent(&library, &events);
        for (id, (adjustments, laid)) in assets.iter().zip(&here) {
            let edit = server.asset(&anna, *id).expect("the asset").edit.expect("an edit");
            assert_eq!((&edit.settings.adjustments, &edit.style), (adjustments, laid));
        }
        let cropped = there(&server)[0].clone().expect("an edit");
        let was = before_there[0].clone().expect("an edit");
        assert_eq!((cropped.quarter_turns, cropped.crop), (1, was.crop));
        library.undo_edits(&edited.undo).expect("undo");
        assert_eq!(edits(&library), before);
        sent(&library, &events);
        assert_eq!(there(&server), before_there);
    }
}

#[test]
fn copied_light_and_colour_replace_those_of_many_photos_offline_and_go_with_the_account() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let mut assets = vec![server.upload_quarters(&anna)];
    assets.extend((1..=3).map(|seed| server.upload(&anna, seed * 60)));
    let video = server.upload_video(&anna);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 5);
    let photos: Vec<i64> = assets.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    let video = key_of(&library, &Scope::Library, video);
    let mut editor = library.editor(photos[0]).expect("the editor");
    editor.set_amount(Setting::Shadows, 30.0);
    editor.lay(offered(&library, photos[0], "look:umber", 100.0), 80.0);
    editor.turn(1);
    library.save_edit(photos[0], &editor).expect("save");
    let mut editor = library.editor(photos[1]).expect("the editor");
    editor.set_ratio(Ratio::Square);
    editor.turn(3);
    editor.set_amount(Setting::Exposure, -0.4);
    library.save_edit(photos[1], &editor).expect("save");
    sent(&library, &events);
    let edit_of = |server: &TestServer, id: Uuid| server.asset(&anna, id).expect("the asset").edit;
    let there = |server: &TestServer| -> Vec<_> {
        assets.iter().map(|id| edit_of(server, *id).map(|edit| (edit.settings, edit.style))).collect()
    };
    let before = there(&server);
    server.stop();

    assert!(!library.has_copied_colour());
    assert_eq!(library.paste_colour_into(&photos).expect("nothing to paste"), Edited::default());
    assert!(!library.copy_colour_of(photos[2]).expect("the photo"), "it has none of its own");
    assert!(!library.has_copied_colour());
    assert!(library.copy_colour_of(photos[0]).expect("the photo"));
    assert!(!library.copy_colour_of(photos[2]).expect("the photo"));
    assert!(library.has_copied_colour(), "the last copy stays");
    assert!(matches!(library.copy_colour_of(4711), Err(Error::UnknownAsset)));
    assert!(matches!(library.paste_colour_into(&[video]), Err(Error::NotAPhoto)));
    let keys = [photos[0], video, photos[1], photos[2], photos[3]];
    let edited = library.paste_colour_into(&keys).expect("paste");
    assert_eq!((edited.count, queue(&library).pending), (3, 1), "the photo itself has them, the video takes none");

    server.restart();
    library.refresh();
    sent(&library, &events);
    let copied = before[0].clone().expect("an edit");
    for (now, was) in there(&server).into_iter().zip(&before) {
        let (now, style) = now.expect("an edit");
        assert_eq!((&now.adjustments, &style), (&copied.0.adjustments, &copied.1));
        let was = was.as_ref().map_or_else(PhotoEdit::none, |(edit, _)| edit.clone());
        assert_eq!(now, PhotoEdit { adjustments: now.adjustments.clone(), ..was }, "as it was turned and cropped");
    }
    library.refresh();
    settle(&events);
    let again = library.paste_colour_into(&photos).expect("paste");
    assert_eq!(again, Edited::default(), "the server says it as this library does");
    library.undo_edits(&edited.undo).expect("undo");
    sent(&library, &events);
    assert_eq!(there(&server), before);

    library.sign_out().expect("signed out");
    assert!(!library.has_copied_colour());
}

#[test]
fn a_style_cannot_be_fitted_without_the_thumbnail_and_is_refused_as_a_whole_only_for_what_it_is() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let assets: Vec<Uuid> = (1..=3).map(|seed| server.upload(&anna, seed)).collect();
    let (library, events, directory, _secrets) = signed_in(&server, &anna, 3);
    let keys: Vec<i64> = assets.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    let clear = offered(&library, keys[0], "look:clear", 100.0);
    let lay = |style: &EditStyle| {
        library.style_photos(&keys, style, &Styling::default()).expect("laid").expect("not stopped")
    };
    settle(&events);
    server.stop();
    std::fs::remove_dir_all(paths(&directory).cache.join("media/thumbnails")).expect("nothing is kept");

    let styled = lay(&clear);
    assert_eq!(styled.edited, Edited::default());
    assert_eq!(styled.missed, [0, 1, 2].map(|index| (keys[index], FittingProblem::Offline)));
    assert_eq!(queue(&library).pending, 0);
    // The one it was offered on was shown.
    assert_eq!(library.kept_photo(&[4711, keys[1], keys[0]]).expect("photos"), Some(keys[0]));
    assert_eq!(library.kept_photo(&keys[1..]).expect("photos"), None);

    let exact = EditStyle { exact: true, ..clear };
    assert_eq!((lay(&exact).edited.count, queue(&library).pending), (3, 1));
    server.restart();
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![assets[1]] })), 200);
    library.refresh();
    wait_for(&events, |event| matches!(event, Event::LeftOut(1)));
    sent(&library, &events);
    let there = || -> Vec<bool> {
        let edits = assets.iter().map(|id| server.asset(&anna, *id).expect("the asset").edit);
        edits.map(|edit| edit.is_some_and(|edit| edit.style.is_some())).collect()
    };
    assert_eq!(there(), [true, false, true]);

    // A look the server does not have.
    let mut unknown = exact;
    unknown.adjustments.look =
        Some(elea_protocol::Look { name: "Gone".to_owned(), lut: Some("ab".repeat(32)), strength: 50.0 });
    assert_eq!(lay(&unknown).edited.count, 2, "one is in the trash");
    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    sent(&library, &events);
    assert_eq!((there(), queue(&library).pending), (vec![true, false, true], 0), "{failed:?}");
    let shown = library.editor(keys[0]).expect("the editor").style().expect("the one before");
    assert_eq!(shown.adjustments.look.map(|look| look.name).as_deref(), Some("clear"));
}

/// A library of one photo whose thumbnail is on its way while `meanwhile` runs, and what came of laying a look over it.
fn styled_while(
    meanwhile: impl FnOnce(&Library, i64, &Styling, &MockServer),
) -> (Result<Option<Styled>, Error>, Library, i64) {
    let mut photo = Vec::new();
    let image =
        image::RgbImage::from_fn(4, 3, |x, y| image::Rgb([60 * x.to_le_bytes()[0], 80, 90 * y.to_le_bytes()[0]]));
    image.write_to(&mut std::io::Cursor::new(&mut photo), image::ImageFormat::Jpeg).expect("a picture");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let answer = ResponseTemplate::new(200).set_body_raw(photo, "image/jpeg");
    let (server, asked, go) = runtime.block_on(holding_back(format!("/api/assets/{ASSET}/thumbnail"), answer.clone()));
    let (next, ..) = runtime.block_on(holding_back(String::new(), answer));
    // What is queued stays queued.
    let busy = Mock::given(path("/api/commands")).respond_with(ResponseTemplate::new(503));
    runtime.block_on(busy.mount(&server));
    let directory = tempfile::tempdir().expect("temp dir");
    let (library, events) = open(&paths(&directory), &MemorySecrets::default());
    library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    wait_for(&events, |event| *event == Event::RefreshFinished);
    let key = library.timeline(&Scope::Library).expect("timeline")[0].key;
    let look = Adjustments { contrast: 20.0, ..Adjustments::default() };
    let none = Adjustments::default;
    let style = EditStyle { adjustments: look, name: None, strength: 100.0, exact: false, own: none(), fitted: none() };
    let run = Styling::default();
    let laid = std::thread::scope(|scope| {
        let laying = scope.spawn(|| library.style_photos(&[key], &style, &run));
        asked.recv_timeout(Duration::from_secs(10)).expect("on its way");
        meanwhile(&library, key, &run, &next);
        drop(go);
        laying.join().expect("no panic")
    });
    (laid, library, key)
}

#[test]
fn a_style_stopped_or_signed_out_of_while_it_is_fitted_changes_nothing() {
    let (stopped, library, key) = styled_while(|_, _, run, _| run.stop());
    assert_eq!(stopped.expect("no error"), None);
    assert_eq!((queue(&library).pending, library.edit_summary(key).expect("edit").status), (0, EditStatus::None));

    // The next account has the same photo.
    let (signed_out, library, _) = styled_while(|library, _, _, next| {
        library.sign_in_elea(&next.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    });
    assert!(matches!(signed_out, Err(Error::SignedOut)), "{signed_out:?}");
    assert_eq!(queue(&library).pending, 0);
}

#[test]
fn a_style_keeps_what_was_made_of_a_photo_while_it_was_fitted() {
    let (styled, library, key) = styled_while(|library, key, _, _| {
        library.turn(&[key], 1).expect("turn");
    });
    let edited = styled.expect("laid").expect("not stopped").edited;
    assert_eq!((edited.count, queue(&library).pending), (1, 2));
    let shown = || library.inner.store.photo_source(key).expect("source").expect("the photo").edits.shown;
    let turned = |style: bool| {
        let edit = serde_json::to_value(shown()).expect("json");
        assert_eq!((&edit["quarterTurns"], edit["style"].is_object()), (&json!(1), style), "{edit}");
    };
    turned(true);
    library.undo_edits(&edited.undo).expect("undo");
    turned(false);
}

#[test]
fn a_photo_goes_back_to_what_it_was_before() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    let size = (320, 240);
    assert!(library.edit_history(key, size).expect("the history").is_empty());

    let mut editor = library.editor(key).expect("the editor");
    editor.set_amount(Setting::Exposure, 0.5);
    editor.turn(1);
    library.save_edit(key, &editor).expect("save");
    sent(&library, &events);
    library.reset_edits(&[key]).expect("reset");
    sent(&library, &events);

    let versions = library.edit_history(key, size).expect("the history");
    let phrases: Vec<_> = versions.iter().map(|version| version.words.phrases.clone()).collect();
    let exposure = Phrase::Amount(Setting::Exposure, 0.5);
    assert_eq!(phrases, [vec![Phrase::Turned, exposure.clone()], vec![Phrase::Reset]]);
    let steps: Vec<_> = versions[0].steps.iter().map(|(words, _)| words.phrases.clone()).collect();
    assert_eq!(steps, [[exposure], [Phrase::Turned]]);
    assert_eq!(versions[0].author.as_deref(), Some("ANNA"));
    assert!(versions[0].created_at > 1_700_000_000 && !versions[0].undone);

    let mut editor = library.editor(key).expect("the editor");
    let room = library.darkroom(key).expect("the photo");
    editor.go_back_to(&versions[0].steps[0].1);
    let (_, shown) = editor.stages().pop().expect("a step");
    let tile = |stage| library.stage_tile(&room, stage, 8).expect("a tile");
    let (before, after) = (tile(&Stage::original()), tile(&shown));
    assert_eq!((after.width, after.height), (8, 8));
    assert!(after.pixels[0] > before.pixels[0], "it is brighter");
    library.save_edit(key, &editor).expect("save");
    sent(&library, &events);
    assert_eq!(
        drawn(&server, &anna, asset),
        PhotoEdit { adjustments: editor.adjustments().clone(), ..PhotoEdit::none() }
    );

    server.stop();
    assert_eq!(library.edit_history(key, size).expect_err("offline").kind(), ErrorKind::Offline);
}

#[test]
fn a_photo_is_not_judged_by_a_thumbnail_that_shows_its_edit() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let edit =
        PhotoEdit { adjustments: Adjustments { saturation: -100.0, ..Adjustments::default() }, ..PhotoEdit::none() };
    let change = PhotoEditChange { asset_id: asset, edit, style: None, steps: Vec::new() };
    assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
    drawn(&server, &anna, asset);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let editor = library.editor(key).expect("the editor");
    let room = library.darkroom(key).expect("the photo");
    // The grey thumbnail of the timeline is here, the other one is not.
    library.image(key, ImageSize::Regular).expect("the thumbnail");
    settle(&events);
    server.stop();
    let sitting = library.sitting(key, &editor.ground(), &room, 8);
    let fitting = library.fitting(&sitting, "look:clear").expect("offers");
    let fitting = fitting.expect("the look");
    assert_eq!(fitting.problem, Some(FittingProblem::Offline));
    assert!(fitting.style.is_some_and(|style| style.exact));
}

#[test]
fn a_tile_of_a_whole_photo_is_drawn_of_its_thumbnail_as_the_server_draws_it() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let (library, events, directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    let tile = |library: &Library| library.image(key, ImageSize::Regular).map(|tile| tile.image);
    tile(&library).expect("the thumbnail");
    settle(&events);
    server.stop();

    assert_eq!(library.editor(key).expect_err("no large picture").kind(), ErrorKind::Offline);
    server.restart();
    let mut editor = library.editor(key).expect("the editor");
    std::fs::remove_dir_all(paths(&directory).cache.join("media/previews")).expect("the large picture goes");
    server.stop();
    editor.set_amount(Setting::Exposure, -0.7);
    editor.turn(1);
    library.save_edit(key, &editor).expect("save");
    let here = tile(&library).expect("drawn of the thumbnail");
    assert_eq!((here.width, here.height), (240, 320));

    editor.set_ratio(Ratio::Square);
    library.save_edit(key, &editor).expect("save");
    assert_eq!(tile(&library).expect_err("a part needs the large picture").kind(), ErrorKind::Offline);
    editor.set_ratio(Ratio::Original);
    library.save_edit(key, &editor).expect("save");

    server.restart();
    library.refresh();
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let there = tile(&library).expect("the server's");
    assert_eq!((there.width, there.height), (here.width, here.height));
    let off = here.pixels.iter().zip(&there.pixels).map(|(one, other)| u64::from(one.abs_diff(*other))).sum::<u64>();
    assert!(off / u64::try_from(here.pixels.len()).expect("a count") < 3, "it does not jump: {off}");
}

#[test]
fn an_undo_leaves_what_someone_made_of_the_photo_since() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let (asset, other) = (server.upload_quarters(&anna), server.upload(&anna, 1));
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);
    let key = key_of(&library, &Scope::Library, asset);
    let undo = library.turn(&[key, key_of(&library, &Scope::Library, other)], 1).expect("turn");
    assert_eq!(undo.count, 2);
    let undo = undo.undo;
    sent(&library, &events);
    drawn(&server, &anna, asset);
    let turn = Command::TurnPhotos(PhotoTurn { asset_ids: vec![asset], quarter_turns: 1 });
    assert_eq!(server.command(&anna, turn), 200);

    library.undo_edits(&undo).expect("undo");
    sent(&library, &events);
    library.refresh();
    settle(&events);
    assert_eq!(drawn(&server, &anna, asset).quarter_turns, 2);
    assert!(server.asset(&anna, other).expect("the photo").edit.is_none());
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let ratio =
        library.timeline(&Scope::Library).expect("timeline").iter().find(|row| row.key == key).map(|row| row.ratio);
    assert_eq!(ratio, Some(320.0 / 240.0));
}

#[test]
fn a_turn_of_a_photo_someone_trashed_is_undone_and_so_is_its_undo() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let (asset, other) = (server.upload_quarters(&anna), server.upload(&anna, 1));
    let (library, events, directory, secrets) = signed_in(&server, &anna, 2);
    let keys = [asset, other].map(|id| key_of(&library, &Scope::Library, id));
    quit(library, &events);
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![asset] })), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let undo = library.turn(&keys, 1).expect("turn").undo;
    library.undo_edits(&undo).expect("undo");
    library.turn(&keys[..1], 3).expect("turn");
    server.restart();
    library.refresh();
    let told = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_)));
    assert!(matches!(told, Event::LeftOut(1)), "{told:?}");
    sent(&library, &events);
    for (id, key) in [asset, other].into_iter().zip(keys) {
        assert!(server.asset(&anna, id).is_some_and(|asset| asset.edit.is_none()));
        assert_eq!(library.edit_summary(key).expect("edit").status, EditStatus::None);
    }
}

/// Whether the server has each of the photos turned to the right.
fn turned(server: &TestServer, user: &User, photos: &[Uuid]) -> Vec<Option<bool>> {
    let is_turned = |asset: AssetSummary| asset.edit.is_some_and(|edit| edit.settings.quarter_turns == 1);
    photos.iter().map(|id| server.asset(user, *id).map(is_turned)).collect()
}

#[test]
fn photos_that_are_gone_or_in_the_trash_do_not_keep_an_edit_from_the_others() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let photos: Vec<Uuid> = (1..=4).map(|seed| server.upload(&anna, seed)).collect();
    let (library, events, directory, secrets) = signed_in(&server, &anna, 4);
    let keys: Vec<i64> = photos.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    quit(library, &events);
    trash_for_good(&server, &anna, photos[0]);
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![photos[1]] })), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let undo = library.turn(&keys, 1).expect("turn");
    assert_eq!(undo.count, 4, "nobody knows yet");
    library.turn(&keys[..2], 1).expect("turn");
    server.restart();
    library.refresh();
    let told = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_)));
    assert!(matches!(told, Event::LeftOut(2)), "once, though the second has no others: {told:?}");
    sent(&library, &events);
    assert_eq!(turned(&server, &anna, &photos), [None, Some(false), Some(true), Some(true)]);
    assert_eq!(library.edit_summary(keys[1]).expect("edit").status, EditStatus::None);

    library.undo_edits(&undo.undo).expect("undo");
    library.refresh();
    let seen = sent(&library, &events);
    assert!(!seen.iter().any(|event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_))), "{seen:?}");
    assert_eq!(turned(&server, &anna, &photos), [None, Some(false), Some(false), Some(false)]);
}

/// Whether the sync tells the user of each of the photos, and if so whether `is` holds.
fn told(server: &TestServer, user: &User, photos: &[Uuid], is: impl Fn(&AssetSummary) -> bool) -> Vec<Option<bool>> {
    photos.iter().map(|id| server.asset(user, *id).map(|asset| is(&asset))).collect()
}

#[test]
fn photos_that_are_gone_or_in_the_trash_do_not_keep_any_change_from_the_others() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let shared = server.share(&anna, &[]);
    let album = Uuid::now_v7();
    let name = "Trip".to_owned();
    assert_eq!(server.command(&anna, Command::CreateAlbum(AlbumName { album_id: album, name })), 200);
    let photos: Vec<Uuid> = (1..=4).map(|seed| server.upload(&anna, seed)).collect();
    let (library, events, directory, secrets) = signed_in(&server, &anna, 4);
    let keys: Vec<i64> = photos.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    quit(library, &events);
    trash_for_good(&server, &anna, photos[0]);
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![photos[1]] })), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let album = album.to_string();
    library.set_favorite(&keys, true).expect("favourite");
    library.set_archived(&keys, true).expect("archive");
    let added = library.add_to_album(&album, &keys).expect("add");
    assert_eq!(library.move_to_library(&keys, true).expect("move").keys.len(), 4, "nobody knows yet");
    server.restart();
    library.refresh();
    let seen = sent(&library, &events);

    let told_of: Vec<_> =
        seen.iter().filter(|event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_))).collect();
    assert!(matches!(told_of[..], [Event::LeftOut(2)]), "once for all of them: {told_of:?}");
    let others = [None, Some(false), Some(true), Some(true)];
    assert_eq!(told(&server, &anna, &photos, |asset| asset.favourite), others);
    assert_eq!(told(&server, &anna, &photos, |asset| asset.archived), others);
    assert_eq!(told(&server, &anna, &photos, |asset| asset.library_id == shared.id), others);
    let trashed = [None, Some(true), Some(false), Some(false)];
    assert_eq!(told(&server, &anna, &photos, |asset| asset.trashed_at.is_some()), trashed);
    let in_album = Scope::Album(album);
    assert_eq!(ids(&library.inner.store, &in_album), set(&photos[2..]));
    assert_eq!(ids(&library.inner.store, &Scope::Favorites), HashSet::new(), "the archive is not among them");
    assert_eq!(ids(&library.inner.store, &Scope::Trash), set(&photos[1..2]));

    library.undo_in_album(&added.undo).expect("undo");
    assert_eq!(ids(&library.inner.store, &in_album), HashSet::new());
    sent(&library, &events);
    library.refresh();
    let seen = settle(&events);
    assert!(!seen.iter().any(|event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_))), "{seen:?}");
    assert_eq!(ids(&library.inner.store, &in_album), HashSet::new());
}

#[test]
fn a_part_of_a_large_change_whose_photos_are_all_gone_is_no_failure() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let photos: Vec<Uuid> = (1..=5).map(|seed| server.upload(&anna, seed)).collect();
    let (library, events, directory, secrets) = signed_in(&server, &anna, 5);
    let ids: Vec<String> = photos.iter().map(Uuid::to_string).collect();
    quit(library, &events);
    trash_for_good(&server, &anna, photos[0]);
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: vec![photos[1], photos[2]] })), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let parts = Change::Favorite { ids, favorite: true }.split(2);
    library.inner.store.enqueue(&parts).expect("enqueue");
    server.restart();
    library.refresh();
    let seen = sent(&library, &events);

    let told_of: Vec<_> =
        seen.iter().filter(|event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_))).collect();
    assert!(matches!(told_of[..], [Event::LeftOut(3)]), "once for all of them: {told_of:?}");
    let favourites = [None, Some(false), Some(false), Some(true), Some(true)];
    assert_eq!(told(&server, &anna, &photos, |asset| asset.favourite), favourites);
    assert_eq!(shown(&library, &Scope::Favorites), set(&photos[3..]));
}

#[test]
fn photos_that_are_gone_already_are_trashed_and_deleted_without_a_word() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let photos: Vec<Uuid> = (1..=5).map(|seed| server.upload(&anna, seed)).collect();
    let trash = |photos: &[Uuid]| Command::Trash(AssetSelection { asset_ids: photos.to_vec() });
    assert_eq!(server.command(&anna, trash(&photos[2..])), 200);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 2);
    let key = |scope: &Scope, index: usize| key_of(&library, scope, photos[index]);
    let shown = [key(&Scope::Library, 0), key(&Scope::Library, 1)];
    let binned = [key(&Scope::Trash, 2), key(&Scope::Trash, 3)];
    quit(library, &events);
    trash_for_good(&server, &anna, photos[0]);
    let delete = Command::DeletePermanently(AssetSelection { asset_ids: vec![photos[2]] });
    assert_eq!(server.command(&anna, delete), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.trash(&shown[..1]).expect("the one that is gone");
    library.trash(&shown).expect("both");
    library.delete_permanently(&binned[..1]).expect("the one that is gone");
    library.delete_permanently(&binned).expect("both");
    server.restart();
    library.refresh();
    let seen = sent(&library, &events);

    assert!(!seen.iter().any(|event| matches!(event, Event::ChangeFailed(..) | Event::LeftOut(_))), "{seen:?}");
    let trashed = [None, Some(true), None, None, Some(true)];
    assert_eq!(told(&server, &anna, &photos, |asset| asset.trashed_at.is_some()), trashed, "only what was asked for");
    assert_eq!(ids(&library.inner.store, &Scope::Library), HashSet::new());
    assert_eq!(ids(&library.inner.store, &Scope::Trash), set(&[photos[1], photos[4]]));
}

#[test]
fn a_photo_restored_elsewhere_is_not_deleted_and_keeps_the_others() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let photos: Vec<Uuid> = (1..=3).map(|seed| server.upload(&anna, seed)).collect();
    assert_eq!(server.command(&anna, Command::Trash(AssetSelection { asset_ids: photos.clone() })), 200);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 0);
    wait_until(&events, || library.timeline(&Scope::Trash).expect("trash").len() == 3);
    let keys: Vec<i64> = photos.iter().map(|id| key_of(&library, &Scope::Trash, *id)).collect();
    quit(library, &events);
    let one = |id: Uuid| AssetSelection { asset_ids: vec![id] };
    assert_eq!(server.command(&anna, Command::DeletePermanently(one(photos[0]))), 200);
    assert_eq!(server.command(&anna, Command::Restore(one(photos[1]))), 200);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    library.delete_permanently(&keys).expect("all three");
    server.restart();
    library.refresh();
    wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    sent(&library, &events);

    assert_eq!(
        told(&server, &anna, &photos, |asset| asset.trashed_at.is_some()),
        [None, Some(false), Some(true)],
        "nothing is deleted"
    );
    assert_eq!(ids(&library.inner.store, &Scope::Library), set(&photos[1..2]));
    assert_eq!(ids(&library.inner.store, &Scope::Trash), set(&photos[2..]));
}

#[test]
fn an_edit_refused_for_what_it_is_is_dropped_and_sent_once() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let photos: Vec<Uuid> = (1..=2).map(|seed| server.upload(&anna, seed)).collect();
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 2);
    let keys: Vec<i64> = photos.iter().map(|id| key_of(&library, &Scope::Library, *id)).collect();
    settle(&events);
    server.stop();
    // No turn the server takes, nor one the app offers.
    library.turn(&keys, 5).expect("queued");
    assert_eq!(library.edit_summary(keys[0]).expect("edit").status, EditStatus::Pending);
    server.restart();
    library.refresh();
    let seen = sent(&library, &events);
    let failed: Vec<_> = seen.iter().filter(|event| matches!(event, Event::ChangeFailed(..))).collect();
    assert!(matches!(failed[..], [Event::ChangeFailed(ErrorKind::InvalidEdit, _)]), "{seen:?}");
    assert!(!seen.iter().any(|event| matches!(event, Event::LeftOut(_))), "{seen:?}");
    assert!(keys.iter().all(|key| library.edit_summary(*key).expect("edit").status == EditStatus::None));
}

#[test]
fn a_photo_that_came_with_an_edit_has_its_untouched_file() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_to(&anna, 10, "photo", "cloud-1");
    assert_eq!(server.upload_to(&anna, 250, "fullSizePhoto", "cloud-1"), asset);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    wait_until(&events, || originals(&library, key).1.is_some());
    let (file, mime_type) = library.untouched(key).expect("the file");
    assert_eq!(mime_type, "image/jpeg");
    assert!(file.starts_with(&[0xff, 0xd8]));
    library.turn(&[key], 1).expect("turn");
    assert_eq!(originals(&library, key), (true, Some(mime_type)));
    settle(&events);
    server.stop();
    assert_eq!(library.untouched(key).expect("kept").0, file);
    assert!(library.text(key, "", true).expect("not asked for").is_empty(), "nobody read the untouched file");
    assert_eq!(library.text(key, "", false).expect_err("offline").kind(), ErrorKind::Offline);
}

#[test]
fn an_edit_of_a_photo_trashed_meanwhile_is_not_saved() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let video = server.upload_video(&anna);
    let (library, _events, _directory, _secrets) = signed_in(&server, &anna, 2);
    let key = key_of(&library, &Scope::Library, asset);
    let refused = library.editor(key_of(&library, &Scope::Library, video)).expect_err("no photo");
    assert_eq!(refused.kind(), ErrorKind::NotAPhoto);
    let mut editor = library.editor(key).expect("the editor");
    editor.mirror();
    library.trash(&[key]).expect("trash");
    assert_eq!(library.save_edit(key, &editor).expect_err("in the trash").kind(), ErrorKind::AssetTrashed);
    library.delete_permanently(&[key]).expect("delete");
    assert_eq!(library.save_edit(key, &editor).expect_err("gone").kind(), ErrorKind::AssetTrashed);
}

/// A picture as it stands in for the one of an edit that cannot be drawn.
fn stand_in(library: &Library, key: i64, size: ImageSize) -> crate::Image {
    assert!(library.image(key, size).is_err(), "it takes the server");
    let kept = library.kept_image(key, size).expect("something is kept");
    assert!(kept.stands_in);
    assert_eq!(kept.version, library.version(key).expect("version"));
    kept.image
}

#[test]
fn an_edit_that_cannot_be_drawn_offline_leaves_the_picture_of_before() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let [turned, cropped] = [0, 20].map(|lighter| server.upload_lighter_quarters(&anna, lighter));
    let dark = Adjustments { exposure: -0.7, ..Adjustments::default() };
    let left = CropArea { left: 0.0, top: 0.0, width: 0.5, height: 1.0 };
    for (asset_id, crop) in [(turned, CropArea::WHOLE), (cropped, left)] {
        let edit = PhotoEdit { crop, adjustments: dark.clone(), ..PhotoEdit::none() };
        let change = PhotoEditChange { asset_id, edit, style: None, steps: Vec::new() };
        assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
        drawn(&server, &anna, asset_id);
    }
    // It never saw them without their edits.
    let (library, events, directory, _secrets) = signed_in(&server, &anna, 2);
    let [first, second] = [turned, cropped].map(|id| key_of(&library, &Scope::Library, id));
    let shown = |key| library.image(key, ImageSize::Regular).expect("the server's").image;
    let before = [first, second].map(shown);
    settle(&events);
    server.stop();

    let kept = library.kept_image(first, ImageSize::Regular).expect("kept");
    assert!(!kept.stands_in);
    assert_eq!(kept.image, before[0]);
    assert_eq!(stand_in(&library, first, ImageSize::Full), before[0], "small, but there");

    let undo = library.reset_edits(&[first, second]).expect("reset").undo;
    assert_eq!(stand_in(&library, first, ImageSize::Regular), before[0]);
    assert_eq!(stand_in(&library, second, ImageSize::Regular), before[1], "another part of the photo, not stretched");
    library.turn(&[first], 1).expect("turn");
    let lying = stand_in(&library, first, ImageSize::Regular);
    assert_eq!((lying.width, lying.height), (before[0].height, before[0].width), "it lies as the photo does");
    let corner = |image: &crate::Image, x: u32| {
        let index = usize::try_from((image.height / 4 * image.width + x) * 4).expect("an index");
        image.pixels[index..index + 3].to_vec()
    };
    let bottom_left = usize::try_from((before[0].height * 3 / 4 * before[0].width + 20) * 4).expect("an index");
    assert_eq!(corner(&lying, lying.width / 4)[..], before[0].pixels[bottom_left..bottom_left + 3]);

    library.undo_edits(&undo).expect("undo");
    let kept = library.kept_image(second, ImageSize::Regular).expect("kept");
    assert_eq!((kept.stands_in, &kept.image), (false, &before[1]), "undone, it is what it was");
    library.reset_edits(&[second]).expect("reset");
    server.restart();
    library.refresh();
    sent(&library, &events);
    let whole = library.image(second, ImageSize::Regular).expect("the file").image;
    assert_ne!((whole.width, whole.height), (before[1].width, before[1].height));
    let kept = library.kept_image(second, ImageSize::Regular).expect("kept");
    assert_eq!((kept.stands_in, kept.image), (false, whole), "nothing of the edit is left");

    std::fs::remove_dir_all(paths(&directory).cache.join("media")).expect("the pictures go");
    assert!(matches!(library.kept_image(second, ImageSize::Regular), Err(Error::NotKept)));
}

/// Which this app cannot draw.
#[test]
fn a_photo_with_masks_is_never_shown_as_if_it_had_none() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let (library, events, _directory, _secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    wait_until(&events, || library.version(key).expect("version") != rendition_version(None));
    for size in [ImageSize::Regular, ImageSize::Full] {
        library.image(key, size).expect("the photo without them");
    }
    // So small that the picture hardly changes.
    let mask = serde_json::json!({
        "circle": { "centre": [0.5, 0.5], "radii": [0.01, 0.01], "feather": 0 }, "adjustments": { "exposure": 0.5 }
    });
    let masks = Some(vec![serde_json::from_value(mask).expect("a mask")]);
    let edit = PhotoEdit { masks, ..PhotoEdit::none() };
    let change = PhotoEditChange { asset_id: asset, edit, style: None, steps: Vec::new() };
    assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
    drawn(&server, &anna, asset);
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    settle(&events);
    server.stop();

    for size in [ImageSize::Regular, ImageSize::Full] {
        assert_eq!(library.image(key, size).expect_err("it takes the server").kind(), ErrorKind::Offline);
        assert!(matches!(library.kept_image(key, size), Err(Error::NotKept)), "the one without them stays away");
    }
    assert!(library.placeholder(key).expect("a blur").is_some());
    library.turn(&[key], 1).expect("turn");
    let summary = library.edit_summary(key).expect("edit");
    assert_eq!((summary.status, summary.later), (EditStatus::Pending, true));
    assert!(matches!(library.kept_image(key, ImageSize::Full), Err(Error::NotKept)));
}

#[test]
fn a_look_without_its_table_does_not_pass_for_drawn() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let swap = server.import_look(&anna, "Swap.cube", SWAP).to_string();
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    let file = library.image(key, ImageSize::Regular).expect("the thumbnail").image;
    let swapped = offered(&library, key, &swap, 100.0);
    quit(library, &events);
    server.stop();
    std::fs::remove_dir_all(paths(&directory).cache.join("media/looks")).expect("the table goes");

    let (library, events) = open(&paths(&directory), &secrets);
    let mut editor = library.editor(key).expect("the editor");
    editor.lay(swapped, 100.0);
    library.save_edit(key, &editor).expect("save");
    assert_eq!(stand_in(&library, key, ImageSize::Regular), file, "as it was before");

    server.restart();
    library.refresh();
    sent(&library, &events);
    drawn(&server, &anna, asset);
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    let edited = library.image(key, ImageSize::Regular).expect("the server's").image;
    assert_ne!(edited, file);
    let kept = library.kept_image(key, ImageSize::Regular).expect("kept");
    assert_eq!((kept.stands_in, kept.image), (false, edited));
}

#[test]
fn a_picture_loaded_before_an_edit_is_found_again_after_it() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    wait_until(&events, || library.version(key).expect("version") != rendition_version(None));
    let file = library.image(key, ImageSize::Regular).expect("the thumbnail").image;
    let edit = PhotoEdit { quarter_turns: 1, ..PhotoEdit::none() };
    for exposure in [-0.7, 0.6] {
        let adjustments = Adjustments { exposure, ..Adjustments::default() };
        let edit = PhotoEdit { adjustments, ..edit.clone() };
        let change = PhotoEditChange { asset_id: asset, edit, style: None, steps: Vec::new() };
        assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
        drawn(&server, &anna, asset);
    }
    wait_until(&events, || library.edit_summary(key).expect("edit").status == EditStatus::Ready);
    quit(library, &events);
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let made = stand_in(&library, key, ImageSize::Regular);
    assert_eq!((made.width, made.height), (file.height, file.width), "made here of the file");
    assert!(red(&made) > red(&file), "as the last edit has it");
    library.reset_edits(&[key]).expect("reset");
    assert_eq!(library.image(key, ImageSize::Regular).expect("kept").image, file);
    quit(library, &events);
}

#[test]
fn a_picture_of_an_edit_not_heard_of_does_not_pass_for_that_of_the_file() {
    let server = TestServer::start();
    let anna = server.admin().clone();
    let asset = server.upload_quarters(&anna);
    let edit = PhotoEdit { quarter_turns: 1, ..PhotoEdit::none() };
    let change = PhotoEditChange { asset_id: asset, edit, style: None, steps: Vec::new() };
    assert_eq!(server.command(&anna, Command::SetPhotoEdit(Box::new(change))), 200);
    drawn(&server, &anna, asset);
    let (library, events, directory, secrets) = signed_in(&server, &anna, 1);
    let key = key_of(&library, &Scope::Library, asset);
    assert_eq!(library.timeline(&Scope::Library).expect("timeline")[0].ratio, 0.75);
    quit(library, &events);
    // As it was before the sync told of the edit.
    let store = rusqlite::Connection::open(paths(&directory).data.join("library.sqlite3")).expect("the store");
    let forget = "UPDATE assets SET edit = NULL, server_edit = NULL, drawn_edit = NULL, rendering_id = NULL";
    assert_eq!(store.execute(forget, []).expect("forgotten"), 1);
    drop(store);

    let (library, _events) = open(&paths(&directory), &secrets);
    let image = library.image(key, ImageSize::Regular).expect("the photo").image;
    assert!(image.width > image.height, "{} by {}", image.width, image.height);
}
