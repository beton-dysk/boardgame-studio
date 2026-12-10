//! Pure mission state machine (no I/O, no async). The server owns one engine
//! per mission session and feeds it model tool calls and manual controller
//! actions. See `docs/mission-protocol.md`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Default number of wires each player starts with.
pub const DEFAULT_WIRES: u32 = 10;
/// Default number of mistakes that lose the mission.
pub const DEFAULT_MISTAKES_LIMIT: u32 = 4;
/// Wire count at (or below) which `low_wires_warning` fires once per player.
pub const LOW_WIRES: u32 = 2;
/// Number of log lines kept in the state.
pub const LOG_LIMIT: usize = 20;

/// Mission phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Setup,
    Playing,
    Won,
    Lost,
}

/// One player at the table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub name: String,
    /// Free-form notes about the player's voice, to help the model attribute speech.
    #[serde(default)]
    pub voice_notes: String,
    /// 0-based seat in registration order.
    pub seat: usize,
    pub wires_left: u32,
}

/// An action announced but not yet resolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingAction {
    /// `inquiry` or `declare`.
    pub kind: String,
    /// The asker (inquiry) or the declaring player.
    pub player: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_player: Option<String>,
    /// Pool key: `"1"`..`"12"` or `"red"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire_value: Option<String>,
}

/// Full mission state as sent to clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionState {
    pub code: String,
    pub players: Vec<Player>,
    pub pool: BTreeMap<String, u32>,
    pub mistakes: u32,
    pub mistakes_limit: u32,
    pub pending_action: Option<PendingAction>,
    pub turn: u32,
    pub phase: Phase,
    pub log: Vec<String>,
}

/// Optional parameters of `reset`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    #[serde(default)]
    pub wires_per_player: Option<u32>,
    #[serde(default)]
    pub mistakes_limit: Option<u32>,
    #[serde(default)]
    pub pool: Option<BTreeMap<String, u32>>,
}

/// Result of every tool call or manual action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutput {
    pub ok: bool,
    pub message: String,
    pub events: Vec<String>,
}

impl ToolOutput {
    fn ok(message: impl Into<String>, events: Vec<String>) -> Self {
        Self { ok: true, message: message.into(), events }
    }
    fn err(message: impl Into<String>) -> Self {
        Self { ok: false, message: message.into(), events: Vec::new() }
    }
}

fn default_pool() -> BTreeMap<String, u32> {
    let mut pool: BTreeMap<String, u32> = (1..=12).map(|v| (v.to_string(), 4)).collect();
    pool.insert("red".into(), 1);
    pool
}

/// The mission engine: state plus the setup used by the next registration.
#[derive(Clone, Debug)]
pub struct MissionEngine {
    state: MissionState,
    wires_per_player: u32,
    warned: BTreeSet<String>,
}

impl MissionEngine {
    pub fn new(code: impl Into<String>) -> Self {
        Self::with_setup(code, &Setup::default())
    }

    pub fn with_setup(code: impl Into<String>, setup: &Setup) -> Self {
        let mut e = Self {
            state: MissionState {
                code: code.into(),
                players: Vec::new(),
                pool: default_pool(),
                mistakes: 0,
                mistakes_limit: DEFAULT_MISTAKES_LIMIT,
                pending_action: None,
                turn: 1,
                phase: Phase::Setup,
                log: Vec::new(),
            },
            wires_per_player: DEFAULT_WIRES,
            warned: BTreeSet::new(),
        };
        e.reset(setup);
        e
    }

    pub fn state(&self) -> &MissionState {
        &self.state
    }

    /// Starts over: no players, phase `setup`, fresh pool and counters.
    pub fn reset(&mut self, setup: &Setup) {
        self.wires_per_player = setup.wires_per_player.unwrap_or(DEFAULT_WIRES);
        self.state.players.clear();
        self.state.pool = setup.pool.clone().unwrap_or_else(default_pool);
        self.state.mistakes = 0;
        self.state.mistakes_limit = setup.mistakes_limit.unwrap_or(DEFAULT_MISTAKES_LIMIT).max(1);
        self.state.pending_action = None;
        self.state.turn = 1;
        self.state.phase = Phase::Setup;
        self.state.log.clear();
        self.warned.clear();
        self.log("Nowa misja.");
    }

    fn log(&mut self, line: impl Into<String>) {
        self.state.log.push(line.into());
        let extra = self.state.log.len().saturating_sub(LOG_LIMIT);
        if extra > 0 {
            self.state.log.drain(..extra);
        }
    }

    /// Resolves a player name: exact (case-insensitive) match first, then a
    /// unique case-insensitive prefix.
    fn find_player(&self, name: &str) -> Result<usize, String> {
        let q = name.trim().to_lowercase();
        if q.is_empty() {
            return Err("Brak nazwy gracza.".into());
        }
        if let Some(i) = self.state.players.iter().position(|p| p.name.to_lowercase() == q) {
            return Ok(i);
        }
        let hits: Vec<usize> = self
            .state
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.name.to_lowercase().starts_with(&q))
            .map(|(i, _)| i)
            .collect();
        match hits.as_slice() {
            [i] => Ok(*i),
            [] => Err(format!("Nie znam gracza „{}”.", name.trim())),
            _ => Err(format!("Nazwa „{}” pasuje do kilku graczy.", name.trim())),
        }
    }

    /// Dispatches a model tool call.
    pub fn apply_tool(&mut self, name: &str, args: &Value) -> ToolOutput {
        match name {
            "register_players" => self.register_players(args),
            "declare_action" => self.declare_action(args),
            "register_inquiry" => self.register_inquiry(args),
            "resolve_turn" => self.resolve_turn(args),
            "trigger_custom_event" => match args.get("eventKey").and_then(Value::as_str) {
                Some(k) => self.trigger(k),
                None => ToolOutput::err("Brak parametru eventKey."),
            },
            other => ToolOutput::err(format!("Nieznane narzędzie „{other}”.")),
        }
    }

    fn require_playing(&self) -> Result<(), ToolOutput> {
        match self.state.phase {
            Phase::Playing => Ok(()),
            Phase::Setup => Err(ToolOutput::err("Najpierw zarejestruj graczy.")),
            Phase::Won | Phase::Lost => Err(ToolOutput::err("Misja jest już zakończona.")),
        }
    }

    fn register_players(&mut self, args: &Value) -> ToolOutput {
        let Some(list) = args.get("players").and_then(Value::as_array) else {
            return ToolOutput::err("Brak listy graczy.");
        };
        let mut players = Vec::new();
        for (seat, p) in list.iter().enumerate() {
            let name = p.get("name").and_then(Value::as_str).unwrap_or("").trim();
            if name.is_empty() {
                return ToolOutput::err("Gracz bez imienia.");
            }
            if players.iter().any(|q: &Player| q.name.to_lowercase() == name.to_lowercase()) {
                return ToolOutput::err(format!("Imię „{name}” się powtarza."));
            }
            players.push(Player {
                name: name.to_string(),
                voice_notes: p.get("voiceNotes").and_then(Value::as_str).unwrap_or("").to_string(),
                seat,
                wires_left: self.wires_per_player,
            });
        }
        if players.is_empty() {
            return ToolOutput::err("Potrzebny co najmniej jeden gracz.");
        }
        let names: Vec<String> = players.iter().map(|p| p.name.clone()).collect();
        self.state.players = players;
        self.state.phase = Phase::Playing;
        self.state.pending_action = None;
        self.warned.clear();
        self.log(format!("Gracze: {}.", names.join(", ")));
        ToolOutput::ok(format!("Zarejestrowano graczy: {}.", names.join(", ")), vec!["intro".into()])
    }

    fn declare_action(&mut self, args: &Value) -> ToolOutput {
        if let Err(e) = self.require_playing() {
            return e;
        }
        let player = match self.player_arg(args, "player") {
            Ok(i) => i,
            Err(e) => return e,
        };
        let action = args.get("actionType").and_then(Value::as_str).unwrap_or("");
        let event = match action {
            "safe_cut" => None,
            "risky_cut" => Some("risky_cut"),
            "equipment" => Some("equipment_used"),
            _ => return ToolOutput::err("actionType musi być: safe_cut, risky_cut lub equipment."),
        };
        let value = match args.get("targetValue") {
            None | Some(Value::Null) => None,
            Some(v) => match wire_key(v) {
                Ok(k) => Some(k),
                Err(e) => return ToolOutput::err(e),
            },
        };
        let name = self.state.players[player].name.clone();
        self.state.pending_action = Some(PendingAction {
            kind: "declare".into(),
            player: name.clone(),
            action_type: Some(action.to_string()),
            target_player: None,
            wire_value: value,
        });
        self.log(format!("{name} deklaruje: {}.", action_label(action)));
        ToolOutput::ok(
            format!("{name} deklaruje: {}.", action_label(action)),
            event.map(String::from).into_iter().collect(),
        )
    }

    fn register_inquiry(&mut self, args: &Value) -> ToolOutput {
        if let Err(e) = self.require_playing() {
            return e;
        }
        let asker = match self.player_arg(args, "asker") {
            Ok(i) => i,
            Err(e) => return e,
        };
        let target = match self.player_arg(args, "targetPlayer") {
            Ok(i) => i,
            Err(e) => return e,
        };
        if asker == target {
            return ToolOutput::err("Gracz nie może pytać samego siebie.");
        }
        let value = match args.get("wireValue").map(wire_key) {
            Some(Ok(k)) => k,
            Some(Err(e)) => return ToolOutput::err(e),
            None => return ToolOutput::err("Brak wireValue."),
        };
        let a = self.state.players[asker].name.clone();
        let t = self.state.players[target].name.clone();
        self.state.pending_action = Some(PendingAction {
            kind: "inquiry".into(),
            player: a.clone(),
            action_type: None,
            target_player: Some(t.clone()),
            wire_value: Some(value.clone()),
        });
        self.log(format!("{a} pyta {t} o {value}."));
        ToolOutput::ok(format!("{a} pyta {t} o {value}."), Vec::new())
    }

    fn resolve_turn(&mut self, args: &Value) -> ToolOutput {
        if let Err(e) = self.require_playing() {
            return e;
        }
        let Some(success) = args.get("success").and_then(Value::as_bool) else {
            return ToolOutput::err("Brak parametru success.");
        };
        let pending = self.state.pending_action.clone();

        if !success {
            self.state.mistakes += 1;
            self.state.pending_action = None;
            self.state.turn += 1;
            let mut events = vec!["mistake".to_string()];
            self.log(format!("Pomyłka {}/{}.", self.state.mistakes, self.state.mistakes_limit));
            if self.state.mistakes >= self.state.mistakes_limit {
                self.state.phase = Phase::Lost;
                events.push("defeat".into());
                self.log("Misja przegrana.");
            }
            return ToolOutput::ok("Pomyłka.", events);
        }

        // Value: explicit, else pending.
        let value = match args.get("wireValue") {
            None | Some(Value::Null) => pending
                .as_ref()
                .and_then(|p| p.wire_value.clone()),
            Some(v) => match wire_key(v) {
                Ok(k) => Some(k),
                Err(e) => return ToolOutput::err(e),
            },
        };
        // Players: explicit, else pending.
        let involved: Vec<usize> = match args.get("playersInvolved") {
            Some(Value::Array(list)) if !list.is_empty() => {
                let mut v = Vec::new();
                for n in list {
                    let Some(n) = n.as_str() else {
                        return ToolOutput::err("playersInvolved musi zawierać imiona.");
                    };
                    match self.find_player(n) {
                        Ok(i) if !v.contains(&i) => v.push(i),
                        Ok(_) => {}
                        Err(e) => return ToolOutput::err(e),
                    }
                }
                v
            }
            _ => match &pending {
                Some(p) => {
                    let mut v = Vec::new();
                    for n in std::iter::once(&p.player).chain(p.target_player.iter()) {
                        match self.find_player(n) {
                            Ok(i) => v.push(i),
                            Err(e) => return ToolOutput::err(e),
                        }
                    }
                    v
                }
                None => Vec::new(),
            },
        };
        if involved.is_empty() {
            return ToolOutput::err("Brak oczekującej akcji i listy graczy.");
        }

        let mut events = vec!["success".to_string()];
        for &i in &involved {
            let p = &mut self.state.players[i];
            p.wires_left = p.wires_left.saturating_sub(1);
        }
        if let Some(v) = &value {
            let count = self.state.pool.entry(v.clone()).or_insert(0);
            *count = count.saturating_sub(involved.len() as u32);
        }
        self.state.pending_action = None;
        self.state.turn += 1;
        let names: Vec<String> =
            involved.iter().map(|&i| self.state.players[i].name.clone()).collect();
        self.log(format!("Sukces: {}.", names.join(", ")));
        self.after_wires_change(&mut events);
        ToolOutput::ok("Sukces.", events)
    }

    /// Emits low-wire warnings and checks victory.
    fn after_wires_change(&mut self, events: &mut Vec<String>) {
        let low: Vec<String> = self
            .state
            .players
            .iter()
            .filter(|p| p.wires_left <= LOW_WIRES && !self.warned.contains(&p.name))
            .map(|p| p.name.clone())
            .collect();
        if !low.is_empty() {
            for n in low {
                self.log(format!("{n} ma mało kabli."));
                self.warned.insert(n);
            }
            events.push("low_wires_warning".into());
        }
        if self.state.phase == Phase::Playing
            && !self.state.players.is_empty()
            && self.state.players.iter().all(|p| p.wires_left == 0)
        {
            self.state.phase = Phase::Won;
            events.push("victory".into());
            self.log("Misja wygrana!");
        }
    }

    /// Emits an arbitrary event key (custom or built-in).
    pub fn trigger(&mut self, event: &str) -> ToolOutput {
        let key = event.trim();
        if key.is_empty() {
            return ToolOutput::err("Pusty klucz zdarzenia.");
        }
        ToolOutput::ok(format!("Zdarzenie: {key}."), vec![key.to_string()])
    }

    /// Manual wire correction; clamps at 0.
    pub fn adjust_wires(&mut self, player: &str, delta: i32) -> ToolOutput {
        let i = match self.find_player(player) {
            Ok(i) => i,
            Err(e) => return ToolOutput::err(e),
        };
        let p = &mut self.state.players[i];
        p.wires_left = p.wires_left.saturating_add_signed(delta);
        let line = format!("{}: {} kabli (ręcznie).", p.name, p.wires_left);
        let still_wires = p.wires_left > 0;
        self.log(line);
        if still_wires && self.state.phase == Phase::Won {
            self.state.phase = Phase::Playing;
        }
        let mut events = Vec::new();
        self.after_wires_change(&mut events);
        ToolOutput::ok("Zmieniono liczbę kabli.", events)
    }

    /// Manual pool correction; clamps at 0.
    pub fn adjust_pool(&mut self, value: &str, delta: i32) -> ToolOutput {
        let key = match wire_key(&Value::String(value.to_string())) {
            Ok(k) => k,
            Err(e) => return ToolOutput::err(e),
        };
        let c = self.state.pool.entry(key.clone()).or_insert(0);
        *c = c.saturating_add_signed(delta);
        let line = format!("Pula {key}: {} (ręcznie).", *c);
        self.log(line);
        ToolOutput::ok("Zmieniono pulę.", Vec::new())
    }

    /// Manual mistake correction; may end (or revive) the mission.
    pub fn adjust_mistakes(&mut self, delta: i32) -> ToolOutput {
        self.state.mistakes = self.state.mistakes.saturating_add_signed(delta);
        let mut events = Vec::new();
        if self.state.phase == Phase::Playing && self.state.mistakes >= self.state.mistakes_limit {
            self.state.phase = Phase::Lost;
            events.push("defeat".to_string());
        } else if self.state.phase == Phase::Lost && self.state.mistakes < self.state.mistakes_limit
        {
            self.state.phase = Phase::Playing;
        }
        self.log(format!("Pomyłki {}/{} (ręcznie).", self.state.mistakes, self.state.mistakes_limit));
        ToolOutput::ok("Zmieniono liczbę pomyłek.", events)
    }

    fn player_arg(&self, args: &Value, key: &str) -> Result<usize, ToolOutput> {
        match args.get(key).and_then(Value::as_str) {
            Some(n) => self.find_player(n).map_err(ToolOutput::err),
            None => Err(ToolOutput::err(format!("Brak parametru {key}."))),
        }
    }

    /// Short Polish text for the model.
    pub fn summary(&self) -> String {
        let s = &self.state;
        let mut out = format!("Tura {}. ", s.turn);
        if s.players.is_empty() {
            out.push_str("Gracze: brak. ");
        } else {
            let ps: Vec<String> =
                s.players.iter().map(|p| format!("{} {} kabli", p.name, p.wires_left)).collect();
            out.push_str(&format!("Gracze: {}. ", ps.join(", ")));
        }
        let mut pool: Vec<String> = (1..=12)
            .filter_map(|v| {
                let c = *s.pool.get(&v.to_string())?;
                (c > 0).then(|| format!("{v}x{c}"))
            })
            .collect();
        for (k, c) in &s.pool {
            if *c > 0 && k == "red" {
                pool.push(format!("czerwone {c}"));
            }
        }
        let pool = if pool.is_empty() { "pusta".to_string() } else { pool.join(", ") };
        out.push_str(&format!("Pula: {pool}. Pomyłki {}/{}.", s.mistakes, s.mistakes_limit));
        match s.phase {
            Phase::Setup => out.push_str(" Faza: przygotowanie, zarejestruj graczy."),
            Phase::Won => out.push_str(" Misja wygrana."),
            Phase::Lost => out.push_str(" Misja przegrana."),
            Phase::Playing => {}
        }
        if let Some(p) = &s.pending_action {
            let value = p.wire_value.as_deref().unwrap_or("?");
            match p.kind.as_str() {
                "inquiry" => out.push_str(&format!(
                    " Oczekuje: {} pyta gracza {} o {}.",
                    p.player,
                    p.target_player.as_deref().unwrap_or("?"),
                    value
                )),
                _ => out.push_str(&format!(
                    " Oczekuje: {} deklaruje: {} (wartość {}).",
                    p.player,
                    action_label(p.action_type.as_deref().unwrap_or("")),
                    value
                )),
            }
        }
        out
    }
}

fn action_label(action: &str) -> &'static str {
    match action {
        "safe_cut" => "bezpieczne cięcie",
        "risky_cut" => "ryzykowne cięcie",
        "equipment" => "użycie sprzętu",
        _ => "akcja",
    }
}

/// Normalizes a wire value (number, numeric string, or red) to a pool key.
fn wire_key(v: &Value) -> Result<String, String> {
    let raw = match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_lowercase(),
        _ => return Err("Nieprawidłowa wartość kabla.".into()),
    };
    if matches!(raw.as_str(), "red" | "czerwony" | "czerwone" | "czerwona") {
        return Ok("red".into());
    }
    match raw.parse::<u32>() {
        Ok(n) if (1..=12).contains(&n) => Ok(n.to_string()),
        _ => Err("Wartość kabla musi być z zakresu 1-12 albo „red”.".into()),
    }
}

/// Polish system instructions for the Realtime model.
pub fn instructions() -> String {
    "Jesteś cichym sędzią-obserwatorem kooperacyjnej gry planszowej o rozbrajaniu kabli. \
Tylko słuchasz rozmowy graczy przy stole. NIGDY nie odpowiadaj tekstem ani głosem: \
cała Twoja praca to wywoływanie narzędzi (listen-only). Jeśli nic nie wymaga zapisu, nie rób nic.\n\
\n\
Na początku, gdy gracze się przedstawią, wywołaj register_players z imionami i krótkimi \
notatkami o głosach (voiceNotes), żeby łatwiej przypisywać wypowiedzi.\n\
\n\
Zasady zapisu:\n\
- Gracz pyta innego, czy ma kabel o wartości N (1-12 albo czerwony): wywołaj register_inquiry.\n\
- Gracz oznajmia, że przetnie kabel: declare_action (safe_cut, risky_cut albo equipment, \
opcjonalnie targetValue).\n\
- Jeśli po zapytaniu (register_inquiry) nikt nie mówi „nie” ani „pudło”, a stół idzie dalej \
(kolejna osoba, kolejne pytanie, cisza), uznaj to za cichy sukces i wywołaj resolve_turn(success=true) \
bez dodatkowych parametrów: wartość i gracze zostaną wzięci z oczekującej akcji.\n\
- Jeśli ktoś powie „nie”, „pudło” albo kabel nie pasuje: resolve_turn(success=false).\n\
- Gracze wymieniają się wartościami lub kilku graczy tnie naraz: podaj wireValue i playersInvolved.\n\
- Własne efekty (np. dramatyczny moment): trigger_custom_event z kluczem zdarzenia.\n\
\n\
Po każdym wywołaniu dostaniesz aktualne podsumowanie stanu; korzystaj z niego, nie zgaduj. \
Jeśli narzędzie zwróci ok:false, nie powtarzaj w nieskończoność: popraw imię lub parametry \
i spróbuj raz jeszcze. Nie zmyślaj zdarzeń, których nie słyszałeś.\n"
        .to_string()
}

/// JSON schemas of the five function tools (Realtime API format).
pub fn tool_schemas() -> Value {
    let wire = json!({
        "type": ["integer", "string"],
        "description": "Wartość kabla 1-12 albo \"red\" dla czerwonego."
    });
    json!([
        {
            "type": "function",
            "name": "register_players",
            "description": "Rejestruje graczy przy stole w kolejności miejsc i rozpoczyna grę.",
            "parameters": {
                "type": "object",
                "properties": {
                    "players": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string"},
                                "voiceNotes": {"type": "string", "description": "Jak brzmi głos gracza."}
                            },
                            "required": ["name"]
                        }
                    }
                },
                "required": ["players"]
            }
        },
        {
            "type": "function",
            "name": "declare_action",
            "description": "Gracz deklaruje akcję: bezpieczne cięcie, ryzykowne cięcie lub użycie sprzętu.",
            "parameters": {
                "type": "object",
                "properties": {
                    "player": {"type": "string"},
                    "actionType": {"type": "string", "enum": ["safe_cut", "risky_cut", "equipment"]},
                    "targetValue": wire
                },
                "required": ["player", "actionType"]
            }
        },
        {
            "type": "function",
            "name": "register_inquiry",
            "description": "Gracz pyta innego gracza o kabel o danej wartości.",
            "parameters": {
                "type": "object",
                "properties": {
                    "asker": {"type": "string"},
                    "targetPlayer": {"type": "string"},
                    "wireValue": wire
                },
                "required": ["asker", "targetPlayer", "wireValue"]
            }
        },
        {
            "type": "function",
            "name": "resolve_turn",
            "description": "Rozstrzyga oczekującą akcję. Bez wireValue i playersInvolved bierze je z oczekującej akcji.",
            "parameters": {
                "type": "object",
                "properties": {
                    "success": {"type": "boolean"},
                    "wireValue": wire,
                    "playersInvolved": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["success"]
            }
        },
        {
            "type": "function",
            "name": "trigger_custom_event",
            "description": "Wywołuje własne zdarzenie (reakcję na ekranie TV) po kluczu.",
            "parameters": {
                "type": "object",
                "properties": {"eventKey": {"type": "string"}},
                "required": ["eventKey"]
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> MissionEngine {
        let mut e = MissionEngine::new("ABCDE");
        let out = e.apply_tool(
            "register_players",
            &json!({"players": [{"name": "Ala", "voiceNotes": "wysoki"}, {"name": "Bartek"}, {"name": "Basia"}]}),
        );
        assert!(out.ok);
        e
    }

    fn inquiry(e: &mut MissionEngine, a: &str, t: &str, v: Value) -> ToolOutput {
        e.apply_tool("register_inquiry", &json!({"asker": a, "targetPlayer": t, "wireValue": v}))
    }

    fn wires(e: &MissionEngine, name: &str) -> u32 {
        e.state().players.iter().find(|p| p.name == name).unwrap().wires_left
    }

    #[test]
    fn register_players_sets_seats_wires_and_intro() {
        let mut e = MissionEngine::with_setup(
            "X",
            &Setup { wires_per_player: Some(6), ..Default::default() },
        );
        assert_eq!(e.state().phase, Phase::Setup);
        let out = e.apply_tool("register_players", &json!({"players": [{"name": "Ala"}, {"name": "Olek"}]}));
        assert_eq!(out.events, vec!["intro"]);
        let s = e.state();
        assert_eq!(s.phase, Phase::Playing);
        assert_eq!(s.players[1].seat, 1);
        assert_eq!(s.players[0].wires_left, 6);
    }

    #[test]
    fn tools_need_registered_players() {
        let mut e = MissionEngine::new("X");
        assert!(!e.apply_tool("resolve_turn", &json!({"success": true})).ok);
        assert!(!e.apply_tool("register_players", &json!({"players": []})).ok);
    }

    #[test]
    fn inquiry_success_uses_pending_defaults() {
        let mut e = engine();
        let out = inquiry(&mut e, "Ala", "Bartek", json!(5));
        assert!(out.ok && out.events.is_empty());
        assert_eq!(e.state().pending_action.as_ref().unwrap().kind, "inquiry");
        let out = e.apply_tool("resolve_turn", &json!({"success": true}));
        assert!(out.ok);
        assert_eq!(out.events, vec!["success"]);
        assert_eq!(wires(&e, "Ala"), 9);
        assert_eq!(wires(&e, "Bartek"), 9);
        assert_eq!(wires(&e, "Basia"), 10);
        assert_eq!(e.state().pool["5"], 2);
        assert_eq!(e.state().turn, 2);
        assert!(e.state().pending_action.is_none());
    }

    #[test]
    fn inquiry_failure_is_mistake() {
        let mut e = engine();
        inquiry(&mut e, "Ala", "Bartek", json!(5));
        let out = e.apply_tool("resolve_turn", &json!({"success": false}));
        assert_eq!(out.events, vec!["mistake"]);
        assert_eq!(e.state().mistakes, 1);
        assert_eq!(wires(&e, "Ala"), 10);
        assert_eq!(e.state().pool["5"], 4);
        assert!(e.state().pending_action.is_none());
        assert_eq!(e.state().turn, 2);
    }

    #[test]
    fn explicit_value_and_players_override_pending() {
        let mut e = engine();
        e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": "red", "playersInvolved": ["basia"]}));
        assert_eq!(wires(&e, "Basia"), 9);
        assert_eq!(e.state().pool["red"], 0);
        e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": "czerwony", "playersInvolved": ["Ala"]}));
        assert_eq!(e.state().pool["red"], 0);
    }

    #[test]
    fn declare_events() {
        let mut e = engine();
        let cases = [("risky_cut", vec!["risky_cut"]), ("equipment", vec!["equipment_used"]), ("safe_cut", vec![])];
        for (t, ev) in cases {
            let out = e.apply_tool("declare_action", &json!({"player": "Ala", "actionType": t, "targetValue": 3}));
            assert!(out.ok);
            assert_eq!(out.events, ev);
        }
        assert!(!e.apply_tool("declare_action", &json!({"player": "Ala", "actionType": "dance"})).ok);
        // Declared safe cut resolves for the declaring player only.
        e.apply_tool("resolve_turn", &json!({"success": true}));
        assert_eq!(wires(&e, "Ala"), 9);
        assert_eq!(wires(&e, "Bartek"), 10);
        assert_eq!(e.state().pool["3"], 3);
    }

    #[test]
    fn low_wires_warning_once_per_player() {
        let mut e = MissionEngine::with_setup("X", &Setup { wires_per_player: Some(4), ..Default::default() });
        e.apply_tool("register_players", &json!({"players": [{"name": "Ala"}, {"name": "Bartek"}]}));
        let step = |e: &mut MissionEngine| {
            e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": 1, "playersInvolved": ["Ala"]}))
        };
        assert_eq!(step(&mut e).events, vec!["success"]); // 3
        assert_eq!(step(&mut e).events, vec!["success", "low_wires_warning"]); // 2
        assert_eq!(step(&mut e).events, vec!["success"]); // 1, already warned
        assert_eq!(step(&mut e).events, vec!["success"]); // 0
    }

    #[test]
    fn victory_when_all_wires_gone() {
        let mut e = MissionEngine::with_setup("X", &Setup { wires_per_player: Some(1), ..Default::default() });
        e.apply_tool("register_players", &json!({"players": [{"name": "Ala"}, {"name": "Bartek"}]}));
        let out = e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": 2, "playersInvolved": ["Ala"]}));
        assert!(!out.events.contains(&"victory".to_string()));
        let out = e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": 2, "playersInvolved": ["Bartek"]}));
        assert!(out.events.contains(&"victory".to_string()));
        assert_eq!(e.state().phase, Phase::Won);
        assert!(!e.apply_tool("resolve_turn", &json!({"success": false})).ok);
    }

    #[test]
    fn defeat_at_mistakes_limit() {
        let mut e = MissionEngine::with_setup("X", &Setup { mistakes_limit: Some(2), ..Default::default() });
        e.apply_tool("register_players", &json!({"players": [{"name": "Ala"}]}));
        assert_eq!(e.apply_tool("resolve_turn", &json!({"success": false})).events, vec!["mistake"]);
        let out = e.apply_tool("resolve_turn", &json!({"success": false}));
        assert_eq!(out.events, vec!["mistake", "defeat"]);
        assert_eq!(e.state().phase, Phase::Lost);
    }

    #[test]
    fn default_mistakes_limit_is_four() {
        assert_eq!(MissionEngine::new("X").state().mistakes_limit, 4);
    }

    #[test]
    fn unknown_player_leaves_state_unchanged() {
        let mut e = engine();
        let before = e.state().clone();
        let out = inquiry(&mut e, "Zenon", "Bartek", json!(5));
        assert!(!out.ok && out.events.is_empty() && !out.message.is_empty());
        let out = e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": 1, "playersInvolved": ["Ala", "Zenon"]}));
        assert!(!out.ok);
        assert_eq!(e.state(), &before);
    }

    #[test]
    fn prefix_and_case_insensitive_match() {
        let mut e = engine();
        // "Ba" is ambiguous (Bartek, Basia); "bar" is unique.
        assert!(!inquiry(&mut e, "Ala", "Ba", json!(5)).ok);
        let out = inquiry(&mut e, "AL", "bar", json!(5));
        assert!(out.ok);
        let p = e.state().pending_action.clone().unwrap();
        assert_eq!(p.player, "Ala");
        assert_eq!(p.target_player.as_deref(), Some("Bartek"));
        // Exact match wins over prefix.
        let mut e2 = MissionEngine::new("X");
        e2.apply_tool("register_players", &json!({"players": [{"name": "Ola"}, {"name": "Olaf"}]}));
        assert!(inquiry(&mut e2, "ola", "Olaf", json!(1)).ok);
        assert_eq!(e2.state().pending_action.as_ref().unwrap().player, "Ola");
    }

    #[test]
    fn pool_never_negative_and_wires_never_negative() {
        let mut e = engine();
        for _ in 0..5 {
            e.apply_tool("resolve_turn", &json!({"success": true, "wireValue": "red", "playersInvolved": ["Ala", "Bartek"]}));
        }
        assert_eq!(e.state().pool["red"], 0);
        assert_eq!(e.adjust_wires("Ala", -50).ok, true);
        assert_eq!(wires(&e, "Ala"), 0);
    }

    #[test]
    fn resolve_without_pending_or_players_fails() {
        let mut e = engine();
        assert!(!e.apply_tool("resolve_turn", &json!({"success": true})).ok);
        // A failure needs no pending action.
        assert!(e.apply_tool("resolve_turn", &json!({"success": false})).ok);
    }

    #[test]
    fn trigger_custom_event_and_unknown_tool() {
        let mut e = engine();
        let out = e.apply_tool("trigger_custom_event", &json!({"eventKey": "dramatic"}));
        assert_eq!(out.events, vec!["dramatic"]);
        assert!(!e.apply_tool("trigger_custom_event", &json!({})).ok);
        assert!(!e.apply_tool("nope", &json!({})).ok);
        assert_eq!(e.trigger("idle").events, vec!["idle"]);
        assert!(!e.trigger("  ").ok);
    }

    #[test]
    fn manual_adjustments() {
        let mut e = engine();
        e.adjust_pool("7", -10);
        assert_eq!(e.state().pool["7"], 0);
        e.adjust_pool("7", 2);
        assert_eq!(e.state().pool["7"], 2);
        assert!(!e.adjust_pool("13", 1).ok);
        assert!(!e.adjust_wires("nobody", 1).ok);
        e.adjust_wires("Ala", -1);
        assert_eq!(wires(&e, "Ala"), 9);
        e.adjust_mistakes(3);
        let out = e.adjust_mistakes(1);
        assert_eq!(out.events, vec!["defeat"]);
        assert_eq!(e.state().phase, Phase::Lost);
        e.adjust_mistakes(-1);
        assert_eq!(e.state().phase, Phase::Playing);
        e.adjust_mistakes(-9);
        assert_eq!(e.state().mistakes, 0);
    }

    #[test]
    fn reset_restores_setup() {
        let mut e = engine();
        e.apply_tool("resolve_turn", &json!({"success": false}));
        e.reset(&Setup { wires_per_player: Some(3), mistakes_limit: Some(7), pool: None });
        let s = e.state();
        assert!(s.players.is_empty());
        assert_eq!((s.mistakes, s.mistakes_limit, s.turn), (0, 7, 1));
        assert_eq!(s.phase, Phase::Setup);
        assert_eq!(s.pool["12"], 4);
        e.apply_tool("register_players", &json!({"players": [{"name": "Ala"}]}));
        assert_eq!(wires(&e, "Ala"), 3);
    }

    #[test]
    fn log_keeps_last_twenty() {
        let mut e = engine();
        for _ in 0..30 {
            e.trigger("x");
            e.adjust_mistakes(0);
        }
        assert_eq!(e.state().log.len(), LOG_LIMIT);
    }

    #[test]
    fn summary_text() {
        let mut e = engine();
        assert_eq!(
            e.summary(),
            "Tura 1. Gracze: Ala 10 kabli, Bartek 10 kabli, Basia 10 kabli. Pula: 1x4, 2x4, 3x4, 4x4, 5x4, 6x4, 7x4, 8x4, 9x4, 10x4, 11x4, 12x4, czerwone 1. Pomyłki 0/4."
        );
        inquiry(&mut e, "Ala", "Bartek", json!(5));
        assert!(e.summary().ends_with("Oczekuje: Ala pyta gracza Bartek o 5."));
    }

    #[test]
    fn state_serializes_per_contract() {
        let mut e = engine();
        inquiry(&mut e, "Ala", "Bartek", json!(5));
        let v = serde_json::to_value(e.state()).unwrap();
        assert_eq!(v["players"][0]["wiresLeft"], 10);
        assert_eq!(v["players"][0]["voiceNotes"], "wysoki");
        assert_eq!(v["pool"]["red"], 1);
        assert_eq!(v["phase"], "playing");
        assert_eq!(v["pendingAction"]["kind"], "inquiry");
        assert_eq!(v["pendingAction"]["targetPlayer"], "Bartek");
        assert_eq!(v["pendingAction"]["wireValue"], "5");
        assert_eq!(v["mistakesLimit"], 4);
    }

    #[test]
    fn instructions_and_tools() {
        let text = instructions();
        assert!(text.contains("resolve_turn(success=true)"));
        assert!(text.contains("listen-only"));
        let tools = tool_schemas();
        let names: Vec<&str> =
            tools.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            ["register_players", "declare_action", "register_inquiry", "resolve_turn", "trigger_custom_event"]
        );
    }
}
