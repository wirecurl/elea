//! What the user pinned to the top of their collections, of an Elea account. The server keeps the list; here it shows
//! offline as well, with what waits in the queue.

use crate::error::{Error, Result};
use crate::model::Pin;
use crate::{Inner, Library, ServerKind, Session, elea};

impl Library {
    /// What is pinned, in the order the user gave it, also what the library shows nothing of, such as an album that is no
    /// longer shared; `None` when the server knows no pins.
    pub fn pins(&self) -> Result<Option<Vec<Pin>>> {
        self.inner.store.pins()
    }

    /// Pins something after all others.
    pub fn pin(&self, pin: &Pin) -> Result<()> {
        self.change_pins(|| self.inner.store.enqueue_pin(pin, true))
    }

    pub fn unpin(&self, pin: &Pin) -> Result<()> {
        self.change_pins(|| self.inner.store.enqueue_pin(pin, false))
    }

    /// Moves a pin right before another one, or to the end without one.
    pub fn move_pin(&self, pin: &Pin, before: Option<&Pin>) -> Result<()> {
        self.change_pins(|| self.inner.store.enqueue_pin_move(pin, before))
    }

    fn change_pins(&self, queue: impl FnOnce() -> Result<bool>) -> Result<()> {
        self.queue_through(|kind| match kind {
            ServerKind::Elea => queue().map(drop),
            ServerKind::Immich => Err(Error::Unsupported),
        })
    }
}

impl Inner {
    /// Fetches the pins. As with the albums, they stay as they were without an answer.
    pub(crate) async fn fetch_pins(&self, client: &elea::Client, session: &Session) -> Result<()> {
        match client.pins().await {
            Ok(pins) => session.stay.keep(|| self.store.keep_pins(pins.as_deref())).ok_or(Error::SignedOut)?,
            Err(error @ (elea::Error::Network(_) | elea::Error::SignedOut)) => Err(error.into()),
            Err(_) => Ok(()),
        }
    }
}
