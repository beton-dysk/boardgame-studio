# civ-draft

Rules of a 3-7 player card-drafting civilization game, mechanically identical to the first edition of the classic game. Built on the `engine` crate. The 2-player variant is out of scope.

## Ids and names

The rules engine works on numbers. The data files name resources and science symbols (`"wood"`, `"gear"`) for readability; the loader (`src/data.rs`) maps those names to ids once, at load. Apart from these fixed rule names, the only text is the English `key` of each card and wonder, which the theme layer (names, icons, art) joins on later. Never add translated names, people's names or pictures here.

| Kind | Ids |
|---|---|
| Resources | `0` wood, `1` clay, `2` stone, `3` ore (raw, brown), `4` glass, `5` loom, `6` papyrus (manufactured, grey): the order of the non-currency entries of `data/resources.json` |
| Science symbols | `0` compass, `1` gear, `2` tablet: the order of `symbols` in `data/resources.json` |
| Cards | `id` in `data/cards.json` (one entry per card and age; `min_players` lists one value per copy) |
| Wonders | `id` in `data/wonders.json`; side A is `sides[0]`, side B is `sides[1]` |
| Seats | `0..n`; the left neighbour of `p` is `p + 1`, the right one `p - 1` (mod n) |

The game server sends only these numeric ids (see `docs/protocol.md`); the names stay in the data files.

## Data format

### Resource registry: `data/resources.json`

```json
{
  "resources": {
    "coin": {"kind": "currency"},
    "wood": {"kind": "raw"},
    "clay": {"kind": "raw"},
    "stone": {"kind": "raw"},
    "ore": {"kind": "raw"},
    "glass": {"kind": "manufactured"},
    "loom": {"kind": "manufactured"},
    "papyrus": {"kind": "manufactured"}
  },
  "symbols": ["compass", "gear", "tablet"]
}
```

Registry order defines the internal ids. Exactly one resource is the `currency` (`coin`): it is valid in costs only, never produced or traded. Every other name used in `cards.json` and `wonders.json` must be in this file; an unknown name makes loading panic with a message naming it.

### Costs

A sparse map of resource name to amount, coins included. Zero amounts are left out, so a free card has `{}`:

```json
"cost": {}
"cost": {"coin": 1}
"cost": {"wood": 1, "ore": 2}
```

### Effects

Tagged objects: `produce`, `points`, `coins`, `shields`, `science`, `science_choice`, `trade_discount`, `coins_per`, `points_per`, and the wonder powers `free_build_once_per_age`, `build_from_discard`, `play_seventh_card`, `copy_neighbour_guild`; see `RawEffect` in `src/data.rs`.

`produce` lists alternative `options`; each option is a bundle (resource name to amount), and the owner gets one of them each turn. Production can be bought by neighbours unless `tradeable` is `false`; the field is written only when false:

```json
{"type": "produce", "options": [{"wood": 1}]}
{"type": "produce", "options": [{"wood": 2}]}
{"type": "produce", "options": [{"stone": 1}, {"wood": 1}]}
{"type": "produce", "options": [{"glass": 1}, {"loom": 1}, {"papyrus": 1}], "tradeable": false}
```

These are Lumber Yard, Sawmill, Timber Yard (stone or wood) and Forum. A bundle may hold several resources and options may differ in size:

```json
{"type": "produce", "options": [{"wood": 2, "stone": 1}]}
{"type": "produce", "options": [{"wood": 2}, {"clay": 1, "ore": 1}]}
```

The first produces 2 wood AND 1 stone every turn; the second 2 wood OR 1 clay and 1 ore. A single option is fixed production. With several options the owner uses one bundle per turn, and so does a neighbour buying from it: any units of one bundle, never units of two bundles. Every option needs at least one resource with a positive amount, and options must not repeat; the loader rejects other shapes with a clear error.

Science symbols and traded resources are names too:

```json
{"type": "science", "symbol": "gear"}
{"type": "trade_discount", "resources": ["glass", "loom", "papyrus"], "sides": ["left", "right"]}
```

### Cards and wonders

```json
{"id": 35, "key": "Temple", "age": 2, "min_players": [3, 6], "category": "civilian",
 "cost": {"wood": 1, "clay": 1, "glass": 1}, "chain_to": [50], "effects": [{"type": "points", "points": 3}]}
```

`chain_to` lists the cards this one makes free. The reverse direction (`chain_from`: owning any of these cards makes this one free) is not stored: the loader derives it from `chain_to`.

A wonder board names the resource it produces (always tradeable) and lists its stages per side:

```json
{"id": 0, "key": "Colossus of Rhodes", "resource": "ore", "sides": [
  {"side": "A", "stages": [{"cost": {"wood": 2}, "effects": [{"type": "points", "points": 3}]}, ...]},
  {"side": "B", "stages": [...]}
]}
```

Unknown fields are rejected, so leftovers of the old numeric format (`"resources": [...]` costs, `amount`, `chain_from`) fail to load.

## Data files

- `data/cards.json` is maintained in the card-forge game (`dziewiec-twarzy-grupy`, the source of truth since 2026-12-07): edit the cards in the studio, export the game bundle and run `tools/cardforge_bundle.py from-bundle` (below). It is never edited by hand. Its building cards are published as the deck `dziewiec-twarzy-grupy-buildings` (one card per copy, id `<key slug>-<roman age, lowercase>-<min players>`, e.g. `timber-yard-i-3`); the web client (`web/src/theme.ts`) looks the deck card up by that id.

- `tools/cardforge_bundle.py` converts the building cards to and from a card-forge game bundle (format `card-forge-game/1`, see „Pakiet gry” in card-forge `docs/studio.md`), the data contract between the studio and game engines. It uses a private theme dictionary (JSON, or YAML with PyYAML; card names, labels, icons and effect text templates, never committed here; `tools/fixtures/dictionary.json` is a neutral placeholder for the tests); the script header documents its layout and the sections it adds (bundle header, category colours, labels of fields, dictionaries and effect parameters, effect text templates). `tests/cardforge_bundle.rs` runs both commands on the fixture dictionary.

  ```sh
  python3 -I crates/civ-draft/tools/cardforge_bundle.py to-bundle path/to/dictionary.yaml -o path/to/bundle.json
  python3 -I crates/civ-draft/tools/cardforge_bundle.py from-bundle path/to/bundle.json -o crates/civ-draft/data/cards.json
  ```

  `to-bundle` writes the dictionaries (`resource` with label, icon and `kind`; `symbol`; `category` with colour; `age`; `players`; `side`; `scope`; `counter`), every effect type with typed parameters and its Polish text, and one element `buildings` (kind `cards`, set `base`) with the fields `name`, `key`, `age`, `players`, `category`, `cost` (amounts of resources, coins included), `chain_to` (card ids; an `icons` field, since card-forge has no multi-choice field kind) and `effects`. There is one card per copy with the deterministic id (`timber-yard-i-3`); `chain_to` lists every copy of each target. Rules effects map one to one, except that `produce` with `"tradeable": false` gets the flag `untradeable`, and a counter is a list of `counter` values: the categories of a `cards` counter (`[raw, manufactured]`) or `[wonder_stages]` / `[defeat_tokens]`.

  `from-bundle` checks the bundle against the card-forge format and writes `cards.json` in the committed format: cards grouped by (`key`, `age`) in bundle order give the numeric ids, their copies give `min_players`, and `chain_to` maps back to numeric ids. Copies of a card must agree on everything but `players`. `to-bundle` followed by `from-bundle` reproduces `data/cards.json` byte for byte. Wonders are not part of the bundle yet.

  The game server reads such a bundle at run time (`src/bundle.rs`, the same conversion in Rust; see `GET /api/cards` in `docs/protocol.md`). `tests/reload.rs` checks that the converted cards equal `data/cards.json`.

- `data/wonders.json` is authored by hand.
- `data/resources.json` is authored by hand.

All three files are embedded at compile time (`include_str!`), so the crate needs no file access and builds for WebAssembly. The web client bundles them too (`web/src/data.ts`).

## Rules notes

- All players choose simultaneously; a turn resolves builds, wonder stages and discards, then coin income (trade payments and yellow-card coins, which count cards the neighbours placed in the same turn).
- After turn 6 the players with the 7th-card power play their last card, the other last cards are discarded, then pending build-from-discard powers resolve (so they can take those cards), then military conflicts.
- Wild science symbols and the copied neighbour guild are chosen at scoring to maximise the score.
