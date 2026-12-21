//! Import of links of the community track generator.
//!
//! The URL hash is JsonURL of `{app: [approach tracks], alt: [altitude
//! tracks], v: 1}`; version 0 is a bare array of approach tracks. Defaults are
//! omitted. The field names are those of card-forge's `src/tracks/link.ts`.
//! Only the JsonURL subset the generator emits is read: objects, arrays, the
//! empty composite `()`, percent-encoded strings (`+` is a space) and quoted
//! strings (`'123'`).
//!
//! [`scenario_from_link`] turns a link into a playable [`Scenario`]:
//!
//! - a link with several approach tracks needs the code of one of them,
//! - the altitude track is the one with the same code as the approach, else
//!   [`default_altitude`] (a link with exactly one altitude track uses it even
//!   when its code differs): seven spaces with reroll tokens on the first (6000
//!   feet) and the fifth (2000 feet),
//! - the generator stores altitude spaces ground-first (index `i` is
//!   `i * 1000` ft, index 0 is the landing round); the import reverses them
//!   so that [`Scenario`] altitude spaces are round-first.

use crate::scenario::{
    AltitudeSpace, AltitudeTrack, ApproachSpace, ApproachTrack, Scenario, ScenarioError,
};

/// Longest accepted link.
const MAX_LINK: usize = 100_000;
/// Deepest nesting of a track link is five.
const MAX_DEPTH: usize = 8;
/// Altitude spaces with a reroll token on the default track.
const DEFAULT_REROLLS: [usize; 2] = [0, 4];
const DEFAULT_ALTITUDE_SPACES: usize = 7;

/// Every track of a link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkTracks {
    pub approach: Vec<ApproachTrack>,
    pub altitude: Vec<AltitudeTrack>,
}

/// The altitude track used when a link has none for the approach.
pub fn default_altitude(code: &str) -> AltitudeTrack {
    AltitudeTrack {
        code: code.into(),
        spaces: (0..DEFAULT_ALTITUDE_SPACES)
            .map(|i| AltitudeSpace {
                reroll: DEFAULT_REROLLS.contains(&i),
                ..AltitudeSpace::default()
            })
            .collect(),
        ..AltitudeTrack::default()
    }
}

/// True if `input` looks like a generator link or its hash.
pub fn is_link(input: &str) -> bool {
    let text = input.trim();
    ["http://", "https://", "#", "("]
        .iter()
        .any(|p| text.starts_with(p))
}

/// The scenario of the approach track `track` (may be `None` when the link has
/// only one).
pub fn scenario_from_link(input: &str, track: Option<&str>) -> Result<Scenario, ScenarioError> {
    let tracks = parse_link(input)?;
    let codes = || {
        let codes: Vec<&str> = tracks.approach.iter().map(|t| t.code.as_str()).collect();
        codes.join(", ")
    };
    let approach = match track {
        Some(code) => tracks
            .approach
            .iter()
            .find(|t| t.code == code)
            .ok_or_else(|| {
                error(format!(
                    "no approach track `{code}` in the link: {}",
                    codes()
                ))
            })?,
        None => match tracks.approach.as_slice() {
            [only] => only,
            [] => return Err(error("the link has no approach track")),
            _ => {
                return Err(error(format!(
                    "the link has several approach tracks, choose one of: {}",
                    codes()
                )))
            }
        },
    };
    let altitude = tracks
        .altitude
        .iter()
        .find(|t| t.code == approach.code)
        .or(match tracks.altitude.as_slice() {
            [only] => Some(only),
            _ => None,
        })
        .cloned()
        .unwrap_or_else(|| default_altitude(&approach.code));
    let scenario = Scenario {
        approach: approach.clone(),
        altitude,
    };
    scenario.validate()?;
    Ok(scenario)
}

/// Reads a full generator URL or its hash.
pub fn parse_link(input: &str) -> Result<LinkTracks, ScenarioError> {
    let text = input.trim();
    if text.len() > MAX_LINK {
        return Err(error("the link is too long"));
    }
    let lower = text.to_ascii_lowercase();
    let payload = if lower.starts_with("http://") || lower.starts_with("https://") {
        text.split_once('#').map_or("", |(_, hash)| hash)
    } else {
        text.strip_prefix('#').unwrap_or(text)
    };
    if payload.is_empty() {
        return Err(error("the link has no track data (nothing after `#`)"));
    }
    let mut parser = Parser {
        text: payload,
        at: 0,
    };
    let root = parser.value(0)?;
    if parser.at != payload.len() {
        return Err(parser.fail("trailing characters"));
    }
    tracks(&root)
}

fn error(message: impl Into<String>) -> ScenarioError {
    ScenarioError(message.into())
}

/// A decoded JsonURL value. All literals are kept as text: the track format
/// tells strings and numbers apart by the key.
#[derive(Debug)]
enum Node {
    Text(String),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
    /// `()`: an empty array or object.
    Empty,
}

impl Node {
    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn list(&self, what: &str) -> Result<&[Node], ScenarioError> {
        match self {
            Node::List(items) => Ok(items),
            Node::Empty => Ok(&[]),
            _ => Err(error(format!("{what} must be a list"))),
        }
    }

    fn object(&self, what: &str) -> Result<&Node, ScenarioError> {
        match self {
            Node::Map(_) | Node::Empty => Ok(self),
            _ => Err(error(format!("{what} must be an object"))),
        }
    }

    fn text(&self, what: &str) -> Result<&str, ScenarioError> {
        match self {
            Node::Text(text) => Ok(text),
            _ => Err(error(format!("{what} must be a value"))),
        }
    }
}

/// The names listed under `key` (`m`, `fg`); none when the key is missing.
fn names<'a>(node: &'a Node, key: &str) -> Result<Vec<&'a str>, ScenarioError> {
    match node.get(key) {
        None => Ok(Vec::new()),
        Some(v) => v.list(key)?.iter().map(|item| item.text(key)).collect(),
    }
}

fn count(node: &Node, key: &str) -> Result<u8, ScenarioError> {
    match node.get(key) {
        None => Ok(0),
        Some(v) => v
            .text(key)?
            .parse()
            .map_err(|_| error(format!("{key} must be a small number"))),
    }
}

fn required<'a>(node: &'a Node, key: &str) -> Result<&'a Node, ScenarioError> {
    node.get(key)
        .ok_or_else(|| error(format!("a track has no `{key}`")))
}

fn flag(node: &Node, key: &str) -> bool {
    node.get("x").is_some_and(|x| x.get(key).is_some())
}

fn approach_space(node: &Node) -> Result<ApproachSpace, ScenarioError> {
    let node = node.object("a space")?;
    let mut space = ApproachSpace {
        planes: count(node, "pc")?,
        traffic_dice: count(node, "td")?,
        ..ApproachSpace::default()
    };
    if let Some(turns) = node.get("trn") {
        let turns = turns.list("trn")?;
        if turns.len() != space.turns.len() {
            return Err(error("trn needs 5 values"));
        }
        for (allowed, value) in space.turns.iter_mut().zip(turns) {
            *allowed = match value.text("trn")? {
                "t" => true,
                "f" => false,
                other => return Err(error(format!("trn value `{other}` is not t or f"))),
            };
        }
    }
    let flags = names(node, "fg")?;
    space.alarm = flags.contains(&"alarm");
    space.silence = flags.contains(&"silence");
    Ok(space)
}

fn approach_track(node: &Node) -> Result<ApproachTrack, ScenarioError> {
    let node = node.object("a track")?;
    let modules = names(node, "m")?
        .into_iter()
        .map(|name| {
            serde_json::from_value(name.into())
                .map_err(|_| error(format!("unknown module `{name}`")))
        })
        .collect::<Result<_, _>>()?;
    Ok(ApproachTrack {
        name: required(node, "n")?.text("n")?.into(),
        code: required(node, "c")?.text("c")?.into(),
        color: node
            .get("clr")
            .map(|v| v.text("clr").map(str::to_string))
            .transpose()?,
        take_off: flag(node, "takeOff"),
        modules,
        spaces: required(node, "s")?
            .list("s")?
            .iter()
            .map(approach_space)
            .collect::<Result<_, _>>()?,
    })
}

fn altitude_track(node: &Node) -> Result<AltitudeTrack, ScenarioError> {
    let node = node.object("a track")?;
    let spaces = required(node, "s")?
        .list("s")?
        .iter()
        .map(|space| {
            let flags = names(space.object("a space")?, "fg")?;
            Ok(AltitudeSpace {
                reroll: flags.contains(&"reroll"),
                turbulence: flags.contains(&"tur-wind"),
                bad_visibility: flags.contains(&"bad-vis"),
            })
        })
        .collect::<Result<Vec<AltitudeSpace>, ScenarioError>>()?;
    let mut spaces = spaces;
    // Ground-first in the generator, round-first in a scenario.
    spaces.reverse();
    Ok(AltitudeTrack {
        code: required(node, "c")?.text("c")?.into(),
        take_off: flag(node, "takeOff"),
        copilot_lands: flag(node, "copilotLands"),
        spaces,
    })
}

/// The list under `key`, empty when the key is missing.
fn optional<'a>(node: &'a Node, key: &str) -> Result<&'a [Node], ScenarioError> {
    match node.get(key) {
        Some(value) => value.list(key),
        None => Ok(&[]),
    }
}

fn tracks(root: &Node) -> Result<LinkTracks, ScenarioError> {
    let (approach, altitude) = match root {
        Node::List(items) => (items.as_slice(), &[] as &[Node]),
        Node::Map(_) => {
            match root.get("v") {
                Some(Node::Text(v)) if v == "1" => {}
                Some(_) => return Err(error("unknown link version")),
                None => return Err(error("not track generator data")),
            }
            (optional(root, "app")?, optional(root, "alt")?)
        }
        Node::Text(_) | Node::Empty => return Err(error("not track generator data")),
    };
    Ok(LinkTracks {
        approach: approach
            .iter()
            .map(approach_track)
            .collect::<Result<_, _>>()?,
        altitude: altitude
            .iter()
            .map(altitude_track)
            .collect::<Result<_, _>>()?,
    })
}

struct Parser<'a> {
    text: &'a str,
    /// Byte offset, always on a character boundary.
    at: usize,
}

impl Parser<'_> {
    fn fail(&self, what: &str) -> ScenarioError {
        error(format!(
            "cannot read the link: {what} at position {}",
            self.at
        ))
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn value(&mut self, depth: usize) -> Result<Node, ScenarioError> {
        if !self.eat(b'(') {
            return Ok(Node::Text(self.atom()?));
        }
        if depth >= MAX_DEPTH {
            return Err(self.fail("too deeply nested"));
        }
        if self.eat(b')') {
            return Ok(Node::Empty);
        }
        let first = self.value(depth + 1)?;
        let node = match first {
            Node::Text(key) if self.eat(b':') => {
                let mut entries = vec![(key, self.value(depth + 1)?)];
                while self.eat(b',') {
                    let key = self.atom()?;
                    if !self.eat(b':') {
                        return Err(self.fail("expected `:`"));
                    }
                    entries.push((key, self.value(depth + 1)?));
                }
                Node::Map(entries)
            }
            first => {
                let mut items = vec![first];
                while self.eat(b',') {
                    items.push(self.value(depth + 1)?);
                }
                Node::List(items)
            }
        };
        if !self.eat(b')') {
            return Err(self.fail("expected `)`"));
        }
        Ok(node)
    }

    /// A string: quoted (may hold structural characters) or bare. Only `''`
    /// may be empty.
    fn atom(&mut self) -> Result<String, ScenarioError> {
        let quoted = self.eat(b'\'');
        let rest = &self.text[self.at..];
        let end = if quoted {
            rest.find('\'')
                .ok_or_else(|| self.fail("unterminated quote"))?
        } else {
            rest.find(['(', ')', ',', ':']).unwrap_or(rest.len())
        };
        if end == 0 && !quoted {
            return Err(self.fail("missing value"));
        }
        let text = decode(&rest[..end]).ok_or_else(|| self.fail("bad encoding"))?;
        self.at += end + usize::from(quoted);
        Ok(text)
    }
}

/// Percent and `+` decoding.
fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let mut hex = || char::from(bytes.next()?).to_digit(16);
                (hex()? * 16 + hex()?) as u8
            }
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::TrackModule;

    // Links produced by card-forge's `toGeneratorLink` (src/tracks/link.ts).
    const POZ: &str = "https://skyteam.fly.dev/#(app:((n:Pozna%C5%84-%C5%81awica,c:POZ,s:((),(pc:1),(pc:1,trn:(f,t,t,t,f)),(pc:2,td:1),(pc:1,trn:(t,t,t,f,f)),(td:1),()),clr:auto)),alt:((c:POZ,s:((fg:(reroll)),(),(),(fg:(reroll)),(),(),()))),v:1)";
    const BASE: &str = "https://skyteam.fly.dev/#(app:((n:Baseline,c:BASE,s:((pc:2),(pc:3),(pc:1),(pc:2),(pc:1),(),()))),v:1)";
    const LANDING: &str = "https://skyteam.fly.dev/#(app:((n:Krak%C3%B3w+%26+okolice+%28noc%29%2C+1%3A+a%2Bb+%232,c:KRK,s:((),(pc:2,td:1,trn:(f,f,t,f,f),fg:(alarm)),(pc:3,td:3,trn:(t,t,f,f,f),fg:(alarm,silence))),m:(ice,fuel),clr:auto)),alt:((c:'123',s:((fg:(reroll)),(fg:(bad-vis,tur-wind)),()))),v:1)";
    const TAKE_OFF: &str = "https://skyteam.fly.dev/#(app:((n:'true',c:'',s:((pc:1,fg:(silence)),()),clr:green,x:(takeOff:()))),alt:((c:T,s:((),(fg:(reroll))),x:(takeOff:(),copilotLands:()))),v:1)";
    const TRICKY: &str = "https://skyteam.fly.dev/#(app:((n:O'Hare+'x'+100%25+%3D+%22q%22;+%5Ba%5D+%3Cb%3E+null,c:'null',s:((),(pc:1))),(n:'-1.5e3',c:'false',s:((),(pc:2))),(n:%27quoted',c:+lead+,s:((),(pc:3)))),v:1)";

    fn planes(s: &Scenario) -> Vec<u8> {
        s.approach.spaces.iter().map(|sp| sp.planes).collect()
    }

    #[test]
    fn poz_link_gives_the_poz_track() {
        let s = scenario_from_link(POZ, None).unwrap();
        assert_eq!(s.approach.name, "Poznań-Ławica");
        assert_eq!(s.approach.code, "POZ");
        assert_eq!(planes(&s), [0, 1, 1, 2, 1, 0, 0]);
        let traffic: Vec<u8> = s.approach.spaces.iter().map(|sp| sp.traffic_dice).collect();
        assert_eq!(traffic, [0, 0, 0, 1, 0, 1, 0]);
        assert_eq!(s.approach.spaces[2].turns, [false, true, true, true, false]);
        assert_eq!(s.approach.spaces[4].turns, [true, true, true, false, false]);
        assert_eq!(s.approach.spaces[0].turns, [true; 5]);
        let rerolls: Vec<bool> = s.altitude.spaces.iter().map(|sp| sp.reroll).collect();
        // Generator (ground-first) rerolls at 0 and 3 become rounds 6 and 3.
        assert_eq!(rerolls, [false, false, false, true, false, false, true]);
        assert_eq!(s.rounds(), 7);
    }

    #[test]
    fn the_hash_alone_and_surrounding_space_are_accepted() {
        let full = scenario_from_link(POZ, None).unwrap();
        let hash = POZ.split_once('#').unwrap().1;
        assert_eq!(scenario_from_link(hash, None).unwrap(), full);
        assert_eq!(scenario_from_link(&format!("#{hash}"), None).unwrap(), full);
        assert_eq!(
            scenario_from_link(&format!("  {POZ}\n"), None).unwrap(),
            full
        );
    }

    #[test]
    fn a_link_without_an_altitude_track_gets_the_default_one() {
        let s = scenario_from_link(BASE, None).unwrap();
        assert_eq!(planes(&s), [2, 3, 1, 2, 1, 0, 0]);
        let rerolls: Vec<bool> = s.altitude.spaces.iter().map(|sp| sp.reroll).collect();
        assert_eq!(rerolls, [true, false, false, false, true, false, false]);
        assert_eq!(s.altitude.code, "BASE");
    }

    #[test]
    fn modules_flags_and_odd_names_come_through() {
        let s = scenario_from_link(LANDING, None).unwrap();
        assert_eq!(s.approach.name, "Kraków & okolice (noc), 1: a+b #2");
        assert_eq!(s.approach.modules, [TrackModule::Ice, TrackModule::Fuel]);
        assert!(s.approach.spaces[1].alarm && !s.approach.spaces[1].silence);
        assert!(s.approach.spaces[2].alarm && s.approach.spaces[2].silence);
        assert_eq!(s.approach.spaces[2].traffic_dice, 3);
        // A quoted code (`'123'`) is text, and its altitude track is matched.
        assert_eq!(s.approach.code, "KRK");
        let tracks = parse_link(LANDING).unwrap();
        assert_eq!(tracks.altitude[0].code, "123");
        assert!(tracks.altitude[0].spaces[1].bad_visibility);
        assert!(tracks.altitude[0].spaces[1].turbulence);
    }

    #[test]
    fn take_off_tracks_parse_but_are_not_played() {
        let tracks = parse_link(TAKE_OFF).unwrap();
        assert!(tracks.approach[0].take_off);
        assert_eq!(tracks.approach[0].code, "");
        assert!(tracks.altitude[0].take_off && tracks.altitude[0].copilot_lands);
        let scenario = scenario_from_link(TAKE_OFF, None).unwrap();
        use engine::Game;
        assert!(crate::game::CrewLanding::new_game(&scenario, 2, 1).is_err());
    }

    #[test]
    fn several_tracks_need_a_code() {
        let tracks = parse_link(TRICKY).unwrap();
        let codes: Vec<&str> = tracks.approach.iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["null", "false", " lead "]);
        let names: Vec<&str> = tracks.approach.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names[0], "O'Hare 'x' 100% = \"q\"; [a] <b> null");
        assert_eq!(names[1], "-1.5e3");
        assert_eq!(names[2], "'quoted'");

        let err = scenario_from_link(TRICKY, None).unwrap_err().to_string();
        assert!(err.contains("several") && err.contains("null"), "{err}");
        let s = scenario_from_link(TRICKY, Some("false")).unwrap();
        assert_eq!(planes(&s), [0, 2]);
        let err = scenario_from_link(TRICKY, Some("nope"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("no approach track"), "{err}");
    }

    #[test]
    fn version_zero_is_a_bare_list_of_tracks() {
        let s = scenario_from_link("(n:Old,c:OLD,s:((pc:1),(),()))", None);
        // A single bare track is not a list of tracks.
        assert!(s.is_err());
        let s = scenario_from_link("((n:Old,c:OLD,s:((pc:1),(),())))", None).unwrap();
        assert_eq!(s.approach.code, "OLD");
        assert_eq!(planes(&s), [1, 0, 0]);
    }

    #[test]
    fn broken_links_are_errors_not_panics() {
        for link in [
            "",
            "#",
            "https://skyteam.fly.dev/",
            "(app:(",
            "(app:((n:A,c:A,s:((),())))))",
            "(app:((n:A,c:A,s:((),(trn:(t,t))))),v:1)",
            "(app:((n:A,c:A,s:((),(pc:x)))),v:1)",
            "(app:((n:A,c:A,s:((),()),m:(warp))),v:1)",
            "(app:((n:A,c:A)),v:1)",
            "(app:((n:%ZZ,c:A,s:((),()))),v:1)",
            "(app:(),v:1)",
        ] {
            assert!(scenario_from_link(link, None).is_err(), "{link:?}");
        }
        let deep = format!("{}x{}", "(".repeat(50), ")".repeat(50));
        assert!(parse_link(&deep).is_err());
        assert!(parse_link(&"a".repeat(MAX_LINK + 1)).is_err());
    }

    #[test]
    fn links_are_recognised() {
        assert!(is_link("https://skyteam.fly.dev/#(app:())"));
        assert!(is_link("#(app:())"));
        assert!(is_link("(app:())"));
        assert!(!is_link("poz"));
        assert!(!is_link("scenario.json"));
    }
}
