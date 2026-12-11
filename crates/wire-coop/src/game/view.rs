//! Public reads of the game: equipment status, the track, helper cards and the per-seat view.

use super::*;

/// Lock state of one equipment card, from the cut wires on the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentStatus {
    /// The card may be used (it has no unlock condition, or the condition
    /// holds). Uses left are tracked apart.
    pub unlocked: bool,
    /// Progress towards the unlock condition (absent for a card without one).
    pub progress: Option<UnlockProgress>,
}

/// Progress of an unlock condition: `have` of `need` (`have` may exceed it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockProgress {
    pub have: u32,
    pub need: u32,
}

/// Cut wires of one value on the progress track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackNumber {
    pub value: u32,
    /// Wires of this value in play (0 when the mission has none).
    pub total: u32,
    pub cut: u32,
}

/// A special wire type (no number) on the progress track, between the numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackSpecial {
    /// Index into the wire table of the view.
    pub wire: WireId,
    pub key: String,
    pub kind: String,
    /// Sort position, e.g. 3.5 between the numbers 3 and 4.
    pub pos: f64,
    /// Copies in play.
    pub total: u32,
    pub cut: u32,
    /// Uncut copies that are face up with a public token.
    pub revealed: u32,
    pub ends_game_on_cut: bool,
}

/// The public progress track: the cut count of every value and the special
/// wires with their sort positions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Values `1..=max(TRACK_VALUES, highest value in play)`.
    pub numbers: Vec<TrackNumber>,
    /// Special wires in play, sorted by position.
    pub specials: Vec<TrackSpecial>,
}

/// Values on the progress track at least (1 to this).
pub const TRACK_VALUES: u32 = 12;

/// Which side of a two-sided helper card faces up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardSide {
    /// Unused: the ability is still there.
    Front,
    /// Used: the card is turned over.
    Back,
}

/// A helper card in play and whether it was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperCard {
    pub seat: PlayerId,
    /// Index into the helpers of the view.
    pub card: usize,
    pub used: bool,
    pub side: CardSide,
}

/// What one player may know: own stands, public reveals and tokens, the
/// failure counter and the public log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub player: PlayerId,
    pub mission: String,
    pub wires: Arc<Vec<WireType>>,
    pub failure_limit: u32,
    pub failures: u32,
    pub toggles: Toggles,
    pub rules: Rules,
    pub equipment: Arc<Vec<Equipment>>,
    pub uses_left: Vec<u32>,
    /// Lock state and unlock progress per equipment card.
    pub equipment_status: Vec<EquipmentStatus>,
    pub helpers: Arc<Vec<Helper>>,
    pub helper_of: Vec<usize>,
    pub helper_used: Vec<bool>,
    /// The helper cards in play, used or not (one per seat).
    pub helper_cards: Vec<HelperCard>,
    /// The public progress track.
    pub track: Track,
    pub players: usize,
    /// The seat that holds each stand.
    pub owners: Vec<PlayerId>,
    pub announced: Vec<bool>,
    /// Info tokens left in the pool per wire type.
    pub tokens_left: Vec<u32>,
    /// The setup marks are going on (`active` is the seat to mark).
    pub marking: bool,
    pub start: PlayerId,
    /// The player to act; absent when the game is over.
    pub active: Option<PlayerId>,
    pub turn: u32,
    pub outcome: Option<Outcome>,
    pub stands: Vec<Vec<SlotView>>,
    pub log: Vec<Event>,
    /// The running streak (goal `streak` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<StreakState>,
    /// State of the turn rules and events.
    #[serde(default, skip_serializing_if = "ModuleState::is_default")]
    pub modules: ModuleState,
}

impl View {
    /// Whether `stand` belongs to the viewer.
    pub fn is_own(&self, stand: StandId) -> bool {
        self.owners[stand] == self.player
    }
}

impl WireCoop {
    /// Cut wires of the numbered `value`.
    pub fn cut_count(&self, value: u32) -> u32 {
        self.stands
            .iter()
            .flatten()
            .filter(|s| s.state == SlotState::Cut && self.wires[s.wire].value == Some(value))
            .count() as u32
    }

    /// Lock state and progress of equipment `card`.
    pub fn equipment_status(&self, card: usize) -> EquipmentStatus {
        match self.equipment[card].unlock {
            None => EquipmentStatus {
                unlocked: true,
                progress: None,
            },
            Some(Unlock::Cut(c)) => {
                let have = self.cut_count(c.value);
                EquipmentStatus {
                    unlocked: have >= c.count,
                    progress: Some(UnlockProgress {
                        have,
                        need: c.count,
                    }),
                }
            }
        }
    }

    /// Whether equipment `card` is unlocked (it has no condition or it holds).
    pub fn is_unlocked(&self, card: usize) -> bool {
        self.equipment_status(card).unlocked
    }

    /// The public progress track: cut wires per value and the special wires.
    pub fn track(&self) -> Track {
        let top = self
            .wires
            .iter()
            .filter_map(|t| t.value)
            .max()
            .unwrap_or(0)
            .max(TRACK_VALUES);
        let numbers = (1..=top)
            .map(|value| TrackNumber {
                value,
                total: self
                    .wires
                    .iter()
                    .filter(|t| t.value == Some(value))
                    .map(|t| t.copies)
                    .sum(),
                cut: self.cut_count(value),
            })
            .collect();
        let count = |w: WireId, state: SlotState| {
            self.stands
                .iter()
                .flatten()
                .filter(|s| s.wire == w && s.state == state)
                .count() as u32
        };
        let specials = self
            .wires
            .iter()
            .enumerate()
            .filter(|(_, t)| t.value.is_none())
            .map(|(w, t)| TrackSpecial {
                wire: w,
                key: t.key.clone(),
                kind: t.kind.clone(),
                pos: t.pos,
                total: t.copies,
                cut: count(w, SlotState::Cut),
                revealed: count(w, SlotState::Marked),
                ends_game_on_cut: t.ends_game_on_cut,
            })
            .collect();
        Track { numbers, specials }
    }

    /// The helper cards in play, one per seat.
    pub fn helper_cards(&self) -> Vec<HelperCard> {
        self.helper_of
            .iter()
            .zip(&self.helper_used)
            .enumerate()
            .map(|(seat, (&card, &used))| HelperCard {
                seat,
                card,
                used,
                side: if used {
                    CardSide::Back
                } else {
                    CardSide::Front
                },
            })
            .collect()
    }
}
