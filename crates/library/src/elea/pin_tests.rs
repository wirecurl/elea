//! What is pinned to the top of the collections: here, on another device and at a server that does not know it.

use elea_protocol::{Collection, Command, Pin as ServerPin, PinSelection};
use reqwest::Method;
use serde_json::json;

use super::server_tests::{DEVICE, one_user, quit, sent};
use super::testing::{MemorySecrets, PASSWORD, TestServer, open, paths, wait_for, wait_until};
use crate::{ErrorKind, Event, Library, Pin};

fn pins(library: &Library) -> Vec<Pin> {
    library.pins().expect("pins").unwrap_or_default()
}

#[test]
fn a_pin_made_offline_joins_those_of_another_device() {
    let mut server = TestServer::start();
    let anna = server.admin().clone();
    let album = server.album(&anna, "Lake", &[]);
    let munich = server.upload_at(&anna, 1, 48.1374, 11.5755);
    let person = server.find_people(&anna, false, &[(Some("Pat"), &[munich])])[0];
    let pin = |pin| assert_eq!(server.command(&anna, Command::Pin(PinSelection { pin })), 200);
    pin(ServerPin::Album { album_id: album });
    let directory = tempfile::tempdir().expect("temp dir");
    let secrets = MemorySecrets::default();
    let (library, events) = open(&paths(&directory), &secrets);
    library.sign_in_elea(&server.url, &anna.username, PASSWORD, DEVICE).expect("sign in");
    let lake = Pin::Album(album.to_string());
    wait_until(&events, || pins(&library) == [lake.clone()] && !library.places().expect("places").is_empty());
    quit(library, &events);
    pin(ServerPin::Collection { collection: Collection::Raw });
    server.stop();

    let (library, events) = open(&paths(&directory), &secrets);
    let (city, pat) = (Pin::Place("Munich".to_owned()), Pin::Person(person.to_string()));
    library.pin(&city).expect("pin");
    library.pin(&pat).expect("pin");
    library.move_pin(&pat, Some(&lake)).expect("move");
    assert_eq!(pins(&library), [pat.clone(), lake.clone(), city.clone()], "at once");
    server.restart();
    library.refresh();
    let expected = [pat.clone(), lake.clone(), Pin::Collection(Collection::Raw), city.clone()];
    wait_until(&events, || pins(&library) == expected);
    sent(&library, &events);
    assert_eq!(pins(&library), expected);

    library.unpin(&lake).expect("unpin");
    sent(&library, &events);
    let told = server.call(&anna, Method::GET, "pins", None);
    let kinds: Vec<_> = told.as_array().expect("pins").iter().map(|pin| pin["kind"].clone()).collect();
    assert_eq!(json!(kinds), json!(["person", "collection", "place"]));

    // What the server refuses goes again.
    let gone = Pin::Album(uuid::Uuid::now_v7().to_string());
    library.pin(&gone).expect("pin");
    let failed = wait_for(&events, |event| matches!(event, Event::ChangeFailed(..)));
    assert!(matches!(failed, Event::ChangeFailed(ErrorKind::AlbumGone, _)), "{failed:?}");
    assert!(!pins(&library).contains(&gone));
}

#[test]
fn a_server_from_before_pins_has_none() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let server = runtime.block_on(one_user());
    let directory = tempfile::tempdir().expect("temp dir");
    let (library, events) = open(&paths(&directory), &MemorySecrets::default());
    library.sign_in_elea(&server.uri(), "anna", PASSWORD, DEVICE).expect("sign in");
    wait_for(&events, |event| *event == Event::RefreshFinished);
    assert_eq!(library.pins().expect("pins"), None);
    let refused = library.pin(&Pin::Favorites).expect_err("no pins");
    assert_eq!(refused.kind(), ErrorKind::Unsupported);
}
