//! The `civ-draft` building cards of the server: built in, or read from the
//! bundle that card-forge publishes (`CARD_BUNDLE_FILE`).
//!
//! The file is looked at only when a new game (a room, a lab run or a lab
//! replay) starts while no other `civ-draft` game is in progress, so the cards
//! never change under a running game. A missing or invalid file keeps the
//! current cards and logs why.

use crate::lock;
use civ_draft::data::{lease_cards, CardSet, CardsLease};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Default)]
struct Inner {
    file: Option<PathBuf>,
    /// The last read: the content, or why it failed. The same outcome again
    /// is not parsed or logged again.
    seen: Mutex<Option<Result<String, String>>>,
}

/// Where the cards come from; clones share their memory of the file.
#[derive(Clone, Debug, Default)]
pub struct CardSource(Arc<Inner>);

impl CardSource {
    /// `None` keeps the built-in cards.
    pub fn new(file: Option<PathBuf>) -> Self {
        CardSource(Arc::new(Inner {
            file,
            seen: Mutex::new(None),
        }))
    }

    /// Leases the cards for a new game, after reloading a changed file if no
    /// game holds a lease.
    pub fn lease(&self) -> CardsLease {
        lease_cards(|| self.changed())
    }

    /// The cards of the file, if it changed and is valid.
    fn changed(&self) -> Option<CardSet> {
        let file = self.0.file.as_ref()?;
        let read = std::fs::read_to_string(file).map_err(|e| e.to_string());
        let mut seen = lock(&self.0.seen);
        if seen.as_ref() == Some(&read) {
            return None;
        }
        let cards = match &read {
            Ok(text) => CardSet::from_bundle(text),
            Err(e) => Err(e.clone()),
        };
        *seen = Some(read);
        match cards {
            Ok(cards) => {
                eprintln!("cards: loaded {} cards from {file:?}", cards.cards().len());
                Some(cards)
            }
            Err(e) => {
                eprintln!("cards: keeping the current cards, cannot use {file:?}: {e}");
                None
            }
        }
    }
}
