//! What users pin to the top of their collections. The list is the server's; what waits in the queue is laid over it.

use elea_protocol::{Command, Pin, PinMove, PinSelection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub(crate) enum PinChange {
    Add {
        pin: Pin,
    },
    Remove {
        pin: Pin,
    },
    /// Right before another pin, or to the end without one.
    Move {
        pin: Pin,
        before: Option<Pin>,
    },
}

/// A pin as the server sent it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum ListedPin {
    Known(Pin),
    /// Of something only a later version knows.
    Later(Value),
}

impl PinChange {
    pub fn command(&self) -> Command {
        match *self {
            Self::Add { pin } => Command::Pin(PinSelection { pin }),
            Self::Remove { pin } => Command::Unpin(PinSelection { pin }),
            Self::Move { pin, before } => Command::MovePin(PinMove { pin, before }),
        }
    }

    /// Changes the list the way the server will, and says whether that is any change.
    pub fn apply(&self, pins: &mut Vec<ListedPin>) -> bool {
        let find = |pins: &[ListedPin], pin: Pin| pins.iter().position(|listed| *listed == ListedPin::Known(pin));
        match *self {
            Self::Add { pin } => {
                let is_new = find(pins, pin).is_none();
                if is_new {
                    pins.push(ListedPin::Known(pin));
                }
                is_new
            }
            Self::Remove { pin } => find(pins, pin).map(|index| pins.remove(index)).is_some(),
            Self::Move { pin, before } => {
                let Some(from) = find(pins, pin).filter(|_| before != Some(pin)) else { return false };
                let moved = pins.remove(from);
                let to = before.and_then(|before| find(pins, before)).unwrap_or(pins.len());
                pins.insert(to, moved);
                to != from
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use elea_protocol::Collection;
    use serde_json::json;

    use super::*;

    const RAW: Pin = Pin::Collection { collection: Collection::Raw };

    /// The list after the change and whether it changed anything, with something a later version pinned in its midst.
    fn after(change: &PinChange) -> (Vec<Value>, bool) {
        let told =
            json!([{ "kind": "favourites" }, { "kind": "trip", "tripId": 7 }, { "kind": "place", "placeId": 1 }]);
        let mut pins: Vec<ListedPin> = serde_json::from_value(told).expect("pins");
        let changed = change.apply(&mut pins);
        let Value::Array(pins) = serde_json::to_value(pins).expect("JSON") else { unreachable!("a list") };
        (pins, changed)
    }

    #[test]
    fn follows_the_rules_of_the_server_and_keeps_what_only_a_later_version_knows() {
        let (favourites, trip, place) = (
            json!({ "kind": "favourites" }),
            json!({ "kind": "trip", "tripId": 7 }),
            json!({ "kind": "place", "placeId": 1 }),
        );
        let basel = Pin::Place { place_id: 1 };
        for (change, expected) in [
            (PinChange::Add { pin: Pin::Places }, Some(vec![&favourites, &trip, &place, &json!({ "kind": "places" })])),
            (PinChange::Add { pin: basel }, None),
            (PinChange::Remove { pin: Pin::Favourites }, Some(vec![&trip, &place])),
            (PinChange::Remove { pin: RAW }, None),
            (PinChange::Move { pin: basel, before: Some(Pin::Favourites) }, Some(vec![&place, &favourites, &trip])),
            (PinChange::Move { pin: Pin::Favourites, before: None }, Some(vec![&trip, &place, &favourites])),
            (PinChange::Move { pin: Pin::Favourites, before: Some(basel) }, Some(vec![&trip, &favourites, &place])),
            (PinChange::Move { pin: Pin::Favourites, before: Some(RAW) }, Some(vec![&trip, &place, &favourites])),
            (PinChange::Move { pin: basel, before: Some(basel) }, None),
            (PinChange::Move { pin: basel, before: None }, None),
            (PinChange::Move { pin: RAW, before: Some(basel) }, None),
        ] {
            let changes = expected.is_some();
            let expected = expected.unwrap_or_else(|| vec![&favourites, &trip, &place]);
            assert_eq!(after(&change), (expected.into_iter().cloned().collect(), changes), "{change:?}");
        }
    }
}
