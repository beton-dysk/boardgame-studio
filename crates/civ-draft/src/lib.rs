//! Rules of a 3-7 player card-drafting civilization game ("civ-draft"),
//! mechanically identical to the first edition of the classic game: three
//! ages of simultaneous drafting, wonder boards with sides A and B, trading
//! with neighbours, chains, military conflicts, science sets and guilds.
//!
//! The rules are numbers only: see [`data`] for the id conventions. The theme
//! (names, icons, art) is joined later by each card's and wonder's `key`.

pub mod bot;
pub mod bundle;
pub mod data;
pub mod game;
pub mod lab;
pub mod score;
pub mod trade;

pub use bot::{HeuristicAgent, Personality, Preset};
pub use lab::CivDraftLab;
pub use game::{Action, CivDraft, CivError, Config, Payment, Phase, PlayerState, SidePolicy, View};
pub use score::ScoreBreakdown;
