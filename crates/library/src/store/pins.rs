//! What the user pinned to the top of their collections.

use elea_protocol::Pin as ServerPin;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

use super::{Store, insert_change, lock};
use crate::backend::elea_id;
use crate::changes::{Change, Json, ListedPin, PinChange};
use crate::error::{Error, Result};
use crate::model::Pin;

impl Store {
    /// Keeps the pins the server told of, `None` when it knows none.
    pub fn keep_pins(&self, pins: Option<&[Value]>) -> Result<()> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM pins", [])?;
        if let Some(pins) = pins {
            transaction.execute("INSERT INTO pins (list) VALUES (?1)", [Json(pins)])?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// What the user pinned, in their order, as far as this version knows it and a place has photos here; `None` when
    /// the server is not known to have pins.
    pub fn pins(&self) -> Result<Option<Vec<Pin>>> {
        let connection = lock(&self.reader);
        let Some(listed) = listed(&connection)? else { return Ok(None) };
        let mut pins = Vec::with_capacity(listed.len());
        for listed in listed {
            let ListedPin::Known(pin) = listed else { continue };
            // Two places of one name are one here.
            pins.extend(shown(&connection, pin)?.filter(|pin| !pins.contains(pin)));
        }
        Ok(Some(pins))
    }

    /// Pins something after all others, or takes its pin away, and queues that. Says whether it was otherwise.
    pub fn enqueue_pin(&self, pin: &Pin, adds: bool) -> Result<bool> {
        self.change_pins(|transaction, listed| {
            let named = named(transaction, pin)?;
            if !adds {
                return Ok(named.into_iter().map(|pin| PinChange::Remove { pin }).collect());
            }
            if named.iter().any(|pin| listed.contains(&ListedPin::Known(*pin))) {
                return Ok(Vec::new());
            }
            Ok(vec![PinChange::Add { pin: *named.first().ok_or(Error::UnknownPlace)? }])
        })
    }

    /// Moves a pin right before another one, or to the end without one, and queues that. Says whether it was elsewhere.
    pub fn enqueue_pin_move(&self, pin: &Pin, before: Option<&Pin>) -> Result<bool> {
        self.change_pins(|transaction, listed| {
            let is_listed = |pin: &ServerPin| listed.contains(&ListedPin::Known(*pin));
            let before = match before {
                Some(before) => named(transaction, before)?.into_iter().find(is_listed),
                None => None,
            };
            let moved = named(transaction, pin)?.into_iter().filter(is_listed);
            Ok(moved.map(|pin| PinChange::Move { pin, before }).collect())
        })
    }

    fn change_pins(&self, make: impl FnOnce(&Transaction<'_>, &[ListedPin]) -> Result<Vec<PinChange>>) -> Result<bool> {
        let mut connection = lock(&self.writer);
        let transaction = connection.transaction()?;
        let mut pins = listed(&transaction)?.ok_or(Error::Unsupported)?;
        let mut changed = false;
        for change in make(&transaction, &pins)? {
            if change.apply(&mut pins) {
                insert_change(&transaction, &Change::Pin(change), None)?;
                changed = true;
            }
        }
        transaction.commit()?;
        Ok(changed)
    }
}

/// What the server told with the queue on top.
fn listed(connection: &Connection) -> rusqlite::Result<Option<Vec<ListedPin>>> {
    let told = connection.prepare_cached("SELECT list FROM pins")?.query_row([], |row| row.get(0)).optional()?;
    let Some(Json(mut pins)) = told else { return Ok(None) };
    let mut queued =
        connection.prepare_cached("SELECT change FROM changes WHERE change ->> '$.kind' = 'pin' ORDER BY id")?;
    for change in queued.query_map([], |row| row.get::<_, Change>(0))? {
        if let Change::Pin(change) = change? {
            change.apply(&mut pins);
        }
    }
    Ok(Some(pins))
}

fn shown(connection: &Connection, pin: ServerPin) -> rusqlite::Result<Option<Pin>> {
    Ok(Some(match pin {
        ServerPin::Favourites => Pin::Favorites,
        ServerPin::Places => Pin::Places,
        ServerPin::Collection { collection } => Pin::Collection(collection),
        ServerPin::Album { album_id } => Pin::Album(album_id.to_string()),
        ServerPin::Person { person_id } => Pin::Person(person_id.to_string()),
        ServerPin::Place { place_id } => {
            let city = connection
                .prepare_cached("SELECT city FROM assets WHERE place_id = ?1 AND city IS NOT NULL LIMIT 1")?
                .query_row([place_id], |row| row.get(0))
                .optional()?;
            return Ok(city.map(Pin::Place));
        }
    }))
}

/// What the server knows it as: a place, which is told apart by its name here, by each that has the name, first the one
/// of the latest photo. None as long as no photo of it was synced with the place's number.
fn named(connection: &Connection, pin: &Pin) -> Result<Vec<ServerPin>> {
    Ok(vec![match pin {
        Pin::Favorites => ServerPin::Favourites,
        Pin::Places => ServerPin::Places,
        Pin::Collection(collection) => ServerPin::Collection { collection: *collection },
        Pin::Album(id) => ServerPin::Album { album_id: elea_id(id)? },
        Pin::Person(id) => ServerPin::Person { person_id: elea_id(id)? },
        Pin::Place(city) => {
            let mut places = connection.prepare_cached(
                "SELECT place_id FROM assets WHERE city = ?1 AND place_id IS NOT NULL AND is_trashed = 0
                 GROUP BY place_id ORDER BY MAX(taken_at) DESC",
            )?;
            let places = places.query_map(params![city], |row| Ok(ServerPin::Place { place_id: row.get(0)? }))?;
            return Ok(places.collect::<rusqlite::Result<_>>()?);
        }
    }])
}

#[cfg(test)]
mod tests {
    use elea_protocol::Collection;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::store::mirror::tests::Household;

    fn tell(home: &Household, pins: &Value) {
        home.store.keep_pins(Some(pins.as_array().expect("a list"))).expect("keep");
    }

    fn pins(home: &Household) -> Vec<Pin> {
        home.store.pins().expect("pins").expect("told")
    }

    /// Adds a photo of the place taken at noon of `day` in May.
    fn photo_at(home: &Household, place: u32, city: &str, day: u32) -> i64 {
        let id = Uuid::now_v7();
        let mut asset = home.asset(id, false, home.anna);
        asset["place"] = json!({
            "id": place, "city": city, "region": null, "countryCode": "DE", "latitude": 48.0, "longitude": 9.0,
        });
        asset["capture"] = json!({ "local": format!("2026-05-{day:02}T12:00:00.000000000"), "offsetSeconds": null, "source": "offset" });
        home.sync(&json!({ "assets": [asset] }));
        home.key(id)
    }

    fn city(name: &str) -> Pin {
        Pin::Place(name.to_owned())
    }

    #[test]
    fn a_server_that_knows_no_pins_takes_none() {
        let home = Household::new();
        assert_eq!(home.store.pins().expect("pins"), None);
        assert!(matches!(home.store.enqueue_pin(&Pin::Favorites, true), Err(Error::Unsupported)));
        tell(&home, &json!([]));
        assert_eq!(pins(&home), []);
        home.store.keep_pins(None).expect("keep");
        assert_eq!(home.store.pins().expect("pins"), None, "as after going back to an older server");
    }

    #[test]
    fn what_is_queued_shows_until_the_server_tells_it_or_refuses_it() {
        let home = Household::new();
        let raw = Pin::Collection(Collection::Raw);
        tell(&home, &json!([{ "kind": "places" }, { "kind": "trip", "tripId": 1 }]));
        assert!(home.store.enqueue_pin(&raw, true).expect("pin"));
        assert!(!home.store.enqueue_pin(&raw, true).expect("pin"), "is there");
        assert!(home.store.enqueue_pin(&Pin::Favorites, true).expect("pin"));
        assert!(home.store.enqueue_pin_move(&Pin::Favorites, Some(&Pin::Places)).expect("move"));
        assert!(!home.store.enqueue_pin_move(&raw, None).expect("move"), "is the last");
        assert_eq!(pins(&home), [Pin::Favorites, Pin::Places, raw.clone()]);
        assert_eq!(home.store.pending_changes().expect("pending"), 3);

        home.refuse();
        assert_eq!(pins(&home), [Pin::Favorites, Pin::Places]);
        // The list may already have what is still in the queue.
        let epoch = home.store.begin_refresh();
        home.send();
        tell(&home, &json!([{ "kind": "places" }, { "kind": "favourites" }]));
        home.sync_since(epoch, &json!({}));
        assert_eq!(pins(&home), [Pin::Favorites, Pin::Places]);
        home.send();
        tell(&home, &json!([{ "kind": "favourites" }]));
        home.sync(&json!({}));
        assert_eq!(pins(&home), [Pin::Favorites], "unpinned elsewhere since");

        assert!(home.store.enqueue_pin(&Pin::Favorites, false).expect("unpin"));
        assert!(!home.store.enqueue_pin(&Pin::Favorites, false).expect("unpin"));
        assert_eq!(pins(&home), []);
        home.store.clear().expect("clear");
        assert_eq!(home.store.pins().expect("pins"), None);
    }

    #[test]
    fn a_city_stands_for_every_place_of_its_name() {
        let home = Household::new();
        photo_at(&home, 1, "Weil", 1);
        photo_at(&home, 2, "Weil", 3);
        let ulm = photo_at(&home, 3, "Ulm", 2);
        tell(&home, &json!([]));
        home.store.enqueue_pin(&city("Weil"), true).expect("pin");
        let (_, change) = home.store.next_change().expect("next").expect("queued");
        assert_eq!(
            change,
            Change::Pin(PinChange::Add { pin: ServerPin::Place { place_id: 2 } }),
            "of the latest photo"
        );
        home.refuse();

        let of = |id: u32| json!({ "kind": "place", "placeId": id });
        tell(&home, &json!([of(1), of(3), of(2), of(9)]));
        assert_eq!(pins(&home), [city("Weil"), city("Ulm")], "nothing here is of the last one");
        assert!(!home.store.enqueue_pin(&city("Weil"), true).expect("pin"), "is there");
        home.store.enqueue_pin_move(&city("Weil"), None).expect("move");
        assert_eq!(pins(&home), [city("Ulm"), city("Weil")]);
        home.store.enqueue_pin(&city("Weil"), false).expect("unpin");
        assert_eq!(pins(&home), [city("Ulm")]);
        assert!(matches!(home.store.enqueue_pin(&city("Bern"), true), Err(Error::UnknownPlace)));

        // The undo of a deletion brings the place back as well.
        while home.store.pending_changes().expect("pending") > 0 {
            home.refuse();
        }
        home.store.enqueue(&[Change::Delete { ids: vec![home.id(ulm).to_string()] }]).expect("delete");
        assert_eq!(pins(&home), [city("Weil")]);
        home.refuse();
        assert_eq!(pins(&home), [city("Weil"), city("Ulm")]);
    }
}
