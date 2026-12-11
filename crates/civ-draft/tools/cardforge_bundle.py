#!/usr/bin/env python3
"""Convert the civ-draft building cards to and from a card-forge game bundle.

Usage:
    python3 -I crates/civ-draft/tools/cardforge_bundle.py to-bundle DICTIONARY [-o bundle.json]
    python3 -I crates/civ-draft/tools/cardforge_bundle.py from-bundle BUNDLE [-o cards.json]

A card-forge game bundle (format `card-forge-game/1`, card-forge docs/studio.md,
"Pakiet gry") is one JSON file with a game's data: dictionaries ("variables"),
effect types, element types and their cards. Looks (designs, slots, art) are
not part of it.

`to-bundle` joins data/cards.json and data/resources.json with the theme
dictionary of this tool (JSON, or YAML when PyYAML is installed; the
real one is private and NEVER committed) and writes the bundle. `from-bundle`
reads a bundle (e.g. exported from the studio after editing) and writes
cards.json in the committed format. to-bundle then from-bundle reproduces
data/cards.json byte for byte. Wonders are out of scope.

The bundle has:

    variables   resource (label, icon, kind), symbol (label, icon),
                category (label, color, icon), age (1-3), players (3-7),
                side, scope, counter (the categories plus wonder_stages and
                defeat_tokens)
    effects     every civ-draft effect type with typed parameters:
                  produce         options (options of resource), untradeable (flag)
                  points          points        coins     coins
                  shields         shields       science   symbol (choice of symbol)
                  science_choice  symbols (choices of symbol, default: all)
                  trade_discount  resources (choices), sides (choices of side)
                  coins_per       counter (choices of counter), scope, coins
                  points_per      counter (choices of counter), scope, points
                  free_build_once_per_age, build_from_discard,
                  play_seventh_card, copy_neighbour_guild (no parameters)
                A counter of cards lists its categories ([raw, manufactured]);
                the other counters are one value ([wonder_stages]).
    elements    one element `buildings` (kind cards, set base) with the fields
                name, key (English key, the join key), age, players, category,
                cost (amounts of resource, coins included), chain_to (card ids,
                an `icons` field: card-forge has no multi-choice field kind)
                and effects. One card per copy (one per `min_players` value)
                with the id `<key slug>-<roman age, lowercase>-<min players>`
                as `card_id`; chain_to lists every copy of each target.

from-bundle groups the cards by (key, age) in bundle order: the order of the
groups gives the numeric ids, the copies give `min_players` (sorted), and
chain_to maps back to numeric ids. Copies of one card must agree on everything
but `players`.

Dictionary sections (all optional; a missing entry falls back to the English
key and is reported on stderr):

    cards:       {card key: name}
    resources:   {resource name: {label, icon}}      (coin included)
    symbols:     {science symbol: {label, icon}}
    categories:  {category: label}
    labels:      {side / scope / counter kind: label}
    effects:     {effect type: template}   (plus `produce_untradeable`)

More sections used by the bundle:

    game:        {id, name, description, styles}   bundle header; styles as in
                 card-forge game.yaml (default: {podstawowy: {label: Podstawowy}})
    categories:  {category: label} or {category: {label, color, icon}}
    ages:        {age number: label}                (default: I, II, III)
    players:     {player count: label}              (default: 3+ ... 7+)
    labels:      also `wonder_stages`, `defeat_tokens` and `untradeable`
    bundle:
      element:   name of the buildings element
      fields:    {field id: label}
      variables: {variable id: label}
      effects:   {effect type: {label, text, params: {param id: label}}}

An effect type's `text` is card-forge rich text with `{param}` placeholders.
Without `bundle.effects.<type>.text` the dictionary template `effects.<type>`
is used when each of its placeholders is a parameter; otherwise the effect has
no text (card-forge then shows its label and parameters) and the tool says so
on stderr. Both commands check the bundle against the card-forge format (the
structure and the rules of the studio's import) and fail with the problems.
"""

import argparse
import json
import re
import sys
from pathlib import Path

TOOLS_DIR = Path(__file__).resolve().parent
DATA_DIR = TOOLS_DIR.parent / "data"
ROMAN = ["I", "II", "III"]

FORMAT = "card-forge-game/1"
ELEMENT = "buildings"
PLAYERS = range(3, 8)
CATEGORIES = ["raw", "manufactured", "civilian", "commercial", "military", "scientific", "guild"]
SIDES = ["left", "right"]
SCOPES = ["self", "neighbours", "self_and_neighbours"]
COUNTER_KINDS = ["wonder_stages", "defeat_tokens"]
DEFAULT_STYLES = {"podstawowy": {"label": "Podstawowy"}}


def slug(key):
    """Lowercase; every run of non-alphanumerics becomes one '-' (as web/src/theme.ts)."""
    return re.sub(r"[^a-z0-9]+", "-", key.lower()).strip("-")


def card_id(card, players):
    return f"{slug(card['key'])}-{ROMAN[card['age'] - 1].lower()}-{players}"


def load_dictionary(path):
    text = Path(path).read_text(encoding="utf-8")
    if path.lower().endswith((".yaml", ".yml")):
        try:
            import yaml  # optional: only needed for YAML dictionaries
        except ImportError:
            sys.exit("cardforge_bundle: reading a YAML dictionary needs PyYAML (or pass a JSON file)")
        data = yaml.safe_load(text)
    else:
        data = json.loads(text)
    if not isinstance(data, dict):
        sys.exit(f"cardforge_bundle: {path}: the dictionary must be a mapping")
    return data


class Theme:
    """Dictionary lookups that fall back to the English key and record what is missing."""

    def __init__(self, dictionary):
        self.d = dictionary
        self.missing = set()

    def _get(self, section, key):
        value = (self.d.get(section) or {}).get(key)
        if value is None:
            self.missing.add(f"{section}.{key}")
        return value

    def label(self, section, key):
        value = self._get(section, key)
        if isinstance(value, dict):
            value = value.get("label")
            if value is None:
                self.missing.add(f"{section}.{key}.label")
        return key if value is None else str(value)

    def icon(self, section, key):
        value = self._get(section, key)
        icon = value.get("icon") if isinstance(value, dict) else None
        if isinstance(value, dict) and icon is None:
            self.missing.add(f"{section}.{key}.icon")
        return key if icon is None else str(icon)

    def template(self, effect_type, variant=None):
        effects = self.d.get("effects") or {}
        if variant and variant in effects:
            return str(effects[variant])
        value = effects.get(effect_type)
        if value is None:
            self.missing.add(f"effects.{effect_type}")
        return None if value is None else str(value)

# Effect types: (param id, kind, variable, default label); `science_choice`
# carries the symbols only as a display default (the rules give all of them).
EFFECTS = {
    "produce": [("options", "options", "resource", "Options"), ("untradeable", "flag", None, "Untradeable")],
    "points": [("points", "number", None, "Points")],
    "coins": [("coins", "number", None, "Coins")],
    "shields": [("shields", "number", None, "Shields")],
    "science": [("symbol", "choice", "symbol", "Symbol")],
    "science_choice": [("symbols", "choices", "symbol", "Symbols")],
    "trade_discount": [("resources", "choices", "resource", "Resources"), ("sides", "choices", "side", "Sides")],
    "coins_per": [("counter", "choices", "counter", "Counts"), ("scope", "choice", "scope", "Scope"), ("coins", "number", None, "Coins")],
    "points_per": [("counter", "choices", "counter", "Counts"), ("scope", "choice", "scope", "Scope"), ("points", "number", None, "Points")],
    "free_build_once_per_age": [],
    "build_from_discard": [],
    "play_seventh_card": [],
    "copy_neighbour_guild": [],
}

# (field id, kind, variable, required, default label), in card value order.
FIELDS = [
    ("name", "text", None, True, "Name"),
    ("key", "text", None, True, "Key"),
    ("age", "choice", "age", True, "Age"),
    ("players", "choice", "players", True, "Players"),
    ("category", "choice", "category", True, "Category"),
    ("cost", "amounts", "resource", False, "Cost"),
    ("chain_to", "icons", None, False, "Chains to"),
    ("effects", "effects", None, False, "Effects"),
]

VARIABLE_LABELS = {
    "resource": "Resources",
    "symbol": "Science symbols",
    "category": "Categories",
    "age": "Ages",
    "players": "Players",
    "side": "Sides",
    "scope": "Scopes",
    "counter": "Counted",
}


def fail(problems, what):
    for p in problems:
        print(f"cardforge_bundle: {p}", file=sys.stderr)
    sys.exit(f"cardforge_bundle: {what} ({len(problems)} problem(s))")


def read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def write_text(path, text):
    if path:
        Path(path).write_text(text, encoding="utf-8", newline="\n")
    else:
        sys.stdout.flush()
        sys.stdout.buffer.write(text.encode("utf-8"))


# --------------------------------------------------------------- to-bundle


def section(dictionary, name):
    value = dictionary.get(name)
    return value if isinstance(value, dict) else {}


def value_entry(label, **attrs):
    """A dictionary value: label first, then the attributes that are set."""
    out = {"label": str(label)}
    out.update({k: v for k, v in attrs.items() if v is not None})
    return out


def themed(theme, section_name, key):
    """Label, colour and icon of a dictionary entry (a label or {label, color, icon})."""
    raw = (theme.d.get(section_name) or {}).get(key)
    label = theme.label(section_name, key)
    if not isinstance(raw, dict):
        return label, None, None
    return label, raw.get("color"), raw.get("icon")


def variables(theme, registry, dictionary):
    labels = section(section(dictionary, "bundle"), "variables")
    ages = section(dictionary, "ages")
    players = section(dictionary, "players")
    categories = {}
    for c in CATEGORIES:
        label, color, icon = themed(theme, "categories", c)
        categories[c] = value_entry(label, color=color, icon=icon)
    values = {
        "resource": {
            r: value_entry(
                theme.label("resources", r),
                icon=(section(section(dictionary, "resources"), r)).get("icon"),
                kind=spec["kind"],
            )
            for r, spec in registry["resources"].items()
        },
        "symbol": {
            s: value_entry(theme.label("symbols", s), icon=section(section(dictionary, "symbols"), s).get("icon"))
            for s in registry["symbols"]
        },
        "category": categories,
        "age": {str(a): value_entry(ages.get(str(a), ROMAN[a - 1])) for a in (1, 2, 3)},
        "players": {str(n): value_entry(players.get(str(n), f"{n}+")) for n in PLAYERS},
        "side": {s: value_entry(theme.label("labels", s)) for s in SIDES},
        "scope": {s: value_entry(theme.label("labels", s)) for s in SCOPES},
        "counter": {**categories, **{k: value_entry(theme.label("labels", k)) for k in COUNTER_KINDS}},
    }
    return {vid: {"label": str(labels.get(vid, VARIABLE_LABELS[vid])), "values": v} for vid, v in values.items()}


PLACEHOLDER = re.compile(r"\{([A-Za-z_][A-Za-z0-9_-]*)\}")


def effect_types(theme, registry, dictionary, notes):
    custom = section(section(dictionary, "bundle"), "effects")
    templates = section(dictionary, "effects")
    out = {}
    for etype, params in EFFECTS.items():
        own = section(custom, etype)
        labels = section(own, "params")
        entry = {"label": str(own.get("label", etype.replace("_", " ").capitalize())), "params": []}
        for pid, kind, variable, label in params:
            p = {"id": pid, "label": str(labels.get(pid, theme.label("labels", pid) if pid == "untradeable" else label)), "kind": kind}
            if variable:
                p["variable"] = variable
            if etype == "science_choice":
                p["default"] = list(registry["symbols"])
            entry["params"].append(p)
        text = own.get("text")
        if text is None and etype in templates:
            text = str(templates[etype])
            unknown = sorted(set(PLACEHOLDER.findall(text)) - {p[0] for p in params})
            if unknown:
                notes.append(f"effects.{etype}: placeholders {unknown} are not parameters; the effect has no text")
                text = None
        if text is not None:
            entry["text"] = str(text)
        out[etype] = entry
    return out


def bundle_effect(effect):
    """A rules effect as a card-forge effect value: type, then the parameters in type order."""
    t = effect["type"]
    if t not in EFFECTS:
        sys.exit(f"cardforge_bundle: unknown effect type {t!r}")
    out = {"type": t}
    if t == "produce":
        out["options"] = effect["options"]
        if effect.get("tradeable") is False:
            out["untradeable"] = True
    elif t in ("coins_per", "points_per"):
        counter = effect["counter"]
        out["counter"] = list(counter["categories"]) if counter["kind"] == "cards" else [counter["kind"]]
        out["scope"] = effect["scope"]
        out[t.split("_")[0]] = effect[t.split("_")[0]]
    else:
        for pid, *_ in EFFECTS[t]:
            if pid in effect:
                out[pid] = effect[pid]
    return out


def to_bundle(cards, registry, dictionary):
    theme = Theme(dictionary)
    notes = []
    game_header = section(dictionary, "game")
    custom = section(dictionary, "bundle")
    field_labels = section(custom, "fields")

    by_id = {c["id"]: c for c in cards}
    copies = {c["id"]: [card_id(c, n) for n in sorted(c["min_players"])] for c in cards}
    order = list(registry["resources"])
    bundle_cards = []
    for card in sorted(cards, key=lambda c: c["id"]):
        cost = {r: card["cost"][r] for r in order if card["cost"].get(r)}
        chain = [cid for target in card["chain_to"] for cid in copies[by_id[target]["id"]]]
        effects = [bundle_effect(e) for e in card["effects"]]
        for n in sorted(card["min_players"]):
            values = {
                "name": theme.label("cards", card["key"]),
                "key": card["key"],
                "age": str(card["age"]),
                "players": str(n),
                "category": card["category"],
                "cost": cost,
                "chain_to": chain,
                "effects": effects,
            }
            values = {k: v for k, v in values.items() if v not in ({}, [])}  # empty values are left out
            bundle_cards.append({"id": card_id(card, n), "count": 1, "values": values})

    game: dict = {"name": str(game_header.get("name", "civ-draft"))}
    if game_header.get("description") is not None:
        game["description"] = str(game_header["description"])
    game["variables"] = variables(theme, registry, dictionary)
    game["effects"] = effect_types(theme, registry, dictionary, notes)
    game["styles"] = game_header.get("styles") or DEFAULT_STYLES
    game["expansions"] = {}
    fields = []
    for fid, kind, variable, required, label in FIELDS:
        f = {"id": fid, "label": str(field_labels.get(fid, label)), "kind": kind}
        if variable:
            f["variable"] = variable
        f["required"] = required
        fields.append(f)
    element = {
        "id": ELEMENT,
        "name": str(custom.get("element", "Buildings")),
        "kind": "cards",
        "set": "base",
        "fields": fields,
        "cards": bundle_cards,
    }
    bundle = {
        "format": FORMAT,
        "id": str(game_header.get("id", "civ-draft")),
        "sets": ["base"],
        "game": game,
        "elements": [element],
    }
    return bundle, theme.missing, notes


# ------------------------------------------------------------- from-bundle


def rules_effect(effect, symbols):
    t = effect["type"]
    if t == "produce":
        out = {"type": t, "options": effect["options"]}
        if effect.get("untradeable"):
            out["tradeable"] = False
        return out
    if t in ("coins_per", "points_per"):
        counter = effect["counter"]
        if len(counter) == 1 and counter[0] in COUNTER_KINDS:
            counter = {"kind": counter[0]}
        elif all(c in CATEGORIES for c in counter):
            counter = {"kind": "cards", "categories": list(counter)}
        else:
            sys.exit(f"cardforge_bundle: {t}: counter {counter} mixes categories and other counters")
        n = t.split("_")[0]
        return {"type": t, "counter": counter, "scope": effect["scope"], n: effect[n]}
    if t == "science_choice":
        if effect.get("symbols", symbols) != symbols:
            sys.exit(f"cardforge_bundle: science_choice gives all symbols {symbols}, not {effect['symbols']}")
        return {"type": t}
    out = {"type": t}
    for pid, *_ in EFFECTS[t]:
        out[pid] = effect[pid]
    return out


OPTIONAL_PARAMS = {("produce", "untradeable"), ("science_choice", "symbols")}


def rules_problems(element):
    """What the rules need beyond the card-forge format (the studio only warns about missing values)."""
    problems = []
    for card in element["cards"]:
        values = card.get("values", {})
        at = f"card {card['id']}"
        for fid, _, _, required, _ in FIELDS:
            if required and values.get(fid) in (None, ""):
                problems.append(f"{at}: missing {fid}")
        for i, effect in enumerate(values.get("effects", [])):
            t = effect.get("type")
            if t not in EFFECTS:
                problems.append(f"{at}: effect {i + 1}: {t!r} is not a civ-draft effect type")
                continue
            for pid, *_ in EFFECTS[t]:
                if (t, pid) not in OPTIONAL_PARAMS and effect.get(pid) in (None, [], {}):
                    problems.append(f"{at}: effect {i + 1} ({t}): missing {pid}")
    return problems


def from_bundle(bundle, registry):
    element = next((e for e in bundle["elements"] if e["id"] == ELEMENT), None)
    if element is None:
        sys.exit(f"cardforge_bundle: the bundle has no element {ELEMENT!r}")
    problems = rules_problems(element)
    if problems:
        fail(problems, "the bundle's cards do not have what the rules need")
    order = list(registry["resources"])
    symbols = list(registry["symbols"])
    groups = {}  # (key, age) -> rules card, in bundle order
    owner = {}  # bundle card id -> (key, age)
    for card in element["cards"]:
        v = card["values"]
        group = (v["key"], int(v["age"]))
        owner[card["id"]] = group
        rules = {
            "category": v["category"],
            "cost": {r: v["cost"][r] for r in order if v.get("cost", {}).get(r)},
            "chain_to": v.get("chain_to", []),
            "effects": [rules_effect(e, symbols) for e in v.get("effects", [])],
        }
        players = int(v["players"])
        if group not in groups:
            groups[group] = {"rules": rules, "min_players": [players]}
            continue
        if groups[group]["rules"] != rules:
            sys.exit(f"cardforge_bundle: copies of {group[0]} (age {group[1]}) differ (card {card['id']})")
        if players in groups[group]["min_players"]:
            sys.exit(f"cardforge_bundle: {group[0]} (age {group[1]}) has two copies for {players}+ players")
        groups[group]["min_players"].append(players)

    ids = {group: i for i, group in enumerate(groups)}
    out = []
    for (key, age), g in groups.items():
        chain = []
        for cid in g["rules"]["chain_to"]:
            if cid not in owner:
                sys.exit(f"cardforge_bundle: {key} (age {age}) chains to unknown card {cid!r}")
            target = ids[owner[cid]]
            if target not in chain:
                chain.append(target)
        out.append({
            "id": ids[(key, age)],
            "key": key,
            "age": age,
            "min_players": sorted(g["min_players"]),
            "category": g["rules"]["category"],
            "cost": g["rules"]["cost"],
            "chain_to": chain,
            "effects": g["rules"]["effects"],
        })
    return out


def cards_json(cards):
    """The committed format of data/cards.json (as it was originally generated)."""
    return "[\n" + ",\n".join("  " + json.dumps(c, ensure_ascii=False) for c in cards) + "\n]\n"


# ------------------------------------------------------- the format check

GAME_ID_RE = re.compile(r"^[a-z][a-z0-9_-]*$")
VALUE_KEY_RE = re.compile(r"^[a-z0-9][a-z0-9_-]*$")
FIELD_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_-]*$")
CARD_ID_RE = re.compile(r"^[A-Za-z][A-Za-z0-9_-]*$")
ICON_RE = re.compile(r"^[a-z][a-z0-9_-]*$")
CSS_VAR_RE = re.compile(r"^[A-Za-z][A-Za-z0-9_-]*$")
HEX_RE = re.compile(r"^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
SET_RE = re.compile(r"^(?:base|draft|expansion:[a-z][a-z0-9_-]*)$")
RESERVED = {"id", "count", "vars", "back", "set"}
FIELD_KINDS = {"text", "richtext", "number", "value", "icons", "art", "choice", "amounts", "effects"}
PARAM_KINDS = {"number", "text", "flag", "choice", "choices", "amounts", "options"}
VARIABLE_KINDS = {"choice", "choices", "amounts", "options"}
ELEMENT_KINDS = {"cards", "tokens", "board", "other"}


def is_label(v):
    return isinstance(v, str) and 1 <= len(v.strip()) <= 80


def is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


def is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def check_keys(obj, allowed, where, problems, required=()):
    if not isinstance(obj, dict):
        problems.append(f"{where}: expected an object")
        return False
    problems.extend(f"{where}.{k}: unknown key" for k in obj if k not in allowed)
    problems.extend(f"{where}: missing {k}" for k in required if k not in obj)
    return True


def check_amounts(value, keys, where, problems):
    if not isinstance(value, dict):
        problems.append(f"{where}: expected amounts (value key -> count)")
        return
    for k, n in value.items():
        if k not in keys:
            problems.append(f"{where}: unknown value {k!r}")
        if not is_int(n) or not 0 <= n <= 999:
            problems.append(f"{where}.{k}: count must be a whole number 0-999")


def check_param_value(p, value, variables, where, problems):
    keys = list((variables.get(p.get("variable")) or {}).get("values", {}))
    kind = p["kind"]
    if kind == "number" and not is_number(value):
        problems.append(f"{where}: must be a number")
    elif kind == "text" and not isinstance(value, (str, int, float)):
        problems.append(f"{where}: must be text")
    elif kind == "flag" and not isinstance(value, bool):
        problems.append(f"{where}: must be true or false")
    elif kind == "choice" and value not in keys:
        problems.append(f"{where}: {value!r} is not one of {keys}")
    elif kind == "choices" and not (isinstance(value, list) and all(isinstance(v, str) and v in keys for v in value)):
        problems.append(f"{where}: values must be among {keys}")
    elif kind == "amounts":
        check_amounts(value, keys, where, problems)
    elif kind == "options":
        if not isinstance(value, list):
            problems.append(f"{where}: expected a list of amounts")
        else:
            for i, option in enumerate(value):
                check_amounts(option, keys, f"{where}.{i}", problems)


def check_game(game, problems):
    if not check_keys(game, {"name", "description", "variables", "effects", "styles", "expansions"}, "game", problems,
                      ("name", "variables", "effects", "styles", "expansions")):
        return {}, {}
    if not is_label(game.get("name")):
        problems.append("game.name: a label of 1-80 characters")
    variables = game.get("variables") or {}
    for vid, var in variables.items():
        at = f"game.variables.{vid}"
        if not GAME_ID_RE.match(vid):
            problems.append(f"{at}: bad variable id")
        if not check_keys(var, {"label", "values"}, at, problems, ("values",)):
            continue
        if "label" in var and not is_label(var["label"]):
            problems.append(f"{at}.label: a label of 1-80 characters")
        if not isinstance(var.get("values"), dict) or not var["values"]:
            problems.append(f"{at}.values: at least one value")
            continue
        for key, value in var["values"].items():
            vat = f"{at}.values.{key}"
            if not VALUE_KEY_RE.match(key):
                problems.append(f"{vat}: bad value key")
            if not isinstance(value, dict):
                problems.append(f"{vat}: expected an object")
                continue
            for name, attr in value.items():
                if name == "label" and not is_label(attr):
                    problems.append(f"{vat}.label: a label of 1-80 characters")
                elif name == "color" and not (isinstance(attr, str) and HEX_RE.match(attr)):
                    problems.append(f"{vat}.color: a #rrggbb colour")
                elif name == "icon" and not (isinstance(attr, str) and ICON_RE.match(attr)):
                    problems.append(f"{vat}.icon: bad icon name")
                elif name not in ("label", "color", "icon") and (not CSS_VAR_RE.match(name) or not isinstance(attr, (str, int, float))):
                    problems.append(f"{vat}.{name}: bad attribute")
    effects = game.get("effects") or {}
    for eid, effect in effects.items():
        at = f"game.effects.{eid}"
        if not (GAME_ID_RE.match(eid) and len(eid) <= 40):
            problems.append(f"{at}: bad effect id")
        if not check_keys(effect, {"label", "params", "text"}, at, problems, ("label",)):
            continue
        if not is_label(effect.get("label")):
            problems.append(f"{at}.label: a label of 1-80 characters")
        ids = []
        for i, p in enumerate(effect.get("params", [])):
            pat = f"{at}.params.{i}"
            if not check_keys(p, {"id", "label", "kind", "variable", "default"}, pat, problems, ("id", "label", "kind")):
                continue
            pid = p.get("id")
            if not (isinstance(pid, str) and FIELD_RE.match(pid)) or pid in RESERVED or pid == "type" or pid in ids:
                problems.append(f"{pat}.id: bad or repeated parameter id {pid!r}")
            ids.append(pid)
            if not is_label(p.get("label")):
                problems.append(f"{pat}.label: a label of 1-80 characters")
            if p.get("kind") not in PARAM_KINDS:
                problems.append(f"{pat}.kind: one of {sorted(PARAM_KINDS)}")
                continue
            if (p["kind"] in VARIABLE_KINDS) != ("variable" in p):
                problems.append(f"{pat}.variable: required exactly for {sorted(VARIABLE_KINDS)}")
            elif "variable" in p and p["variable"] not in variables:
                problems.append(f"{pat}.variable: no dictionary {p['variable']!r}")
            elif p.get("default") is not None:
                check_param_value(p, p["default"], variables, f"{pat}.default", problems)
        text = effect.get("text")
        if text is not None:
            if not isinstance(text, str) or len(text) > 500:
                problems.append(f"{at}.text: text of at most 500 characters")
            else:
                for name in PLACEHOLDER.findall(text):
                    if name not in ids:
                        problems.append(f"{at}.text: {{{name}}} is not a parameter")
    styles = game.get("styles")
    if not isinstance(styles, dict) or not styles or not all(GAME_ID_RE.match(s) for s in styles):
        problems.append("game.styles: at least one style with a lowercase id")
    expansions = game.get("expansions")
    if not isinstance(expansions, dict) or not all(GAME_ID_RE.match(e) for e in expansions):
        problems.append("game.expansions: an object of lowercase ids")
    return variables, effects


def check_effects_value(value, variables, effects, where, problems):
    if not isinstance(value, list):
        problems.append(f"{where}: expected a list of effects")
        return
    for i, item in enumerate(value):
        at = f"{where}.{i}"
        if not isinstance(item, dict) or item.get("type") not in effects:
            problems.append(f"{at}: unknown effect type")
            continue
        params = {p["id"]: p for p in effects[item["type"]].get("params", [])}
        for k, v in item.items():
            if k == "type":
                continue
            if k not in params:
                problems.append(f"{at}.{k}: unknown parameter")
            else:
                check_param_value(params[k], v, variables, f"{at}.{k}", problems)


def check_bundle(bundle):
    """Problems of a bundle against card-forge-game/1 (structure, game and cards)."""
    problems = []
    if not isinstance(bundle, dict) or bundle.get("format") != FORMAT:
        return [f"format: must be {FORMAT!r}"]
    check_keys(bundle, {"$schema", "format", "id", "sets", "game", "elements"}, "bundle", problems,
               ("format", "id", "game", "elements"))
    if not (isinstance(bundle.get("id"), str) and GAME_ID_RE.match(bundle["id"]) and len(bundle["id"]) <= 40):
        problems.append("id: a lowercase game id of at most 40 characters")
    sets = bundle.get("sets", [])
    if not isinstance(sets, list) or not all(isinstance(s, str) and SET_RE.match(s) for s in sets):
        problems.append("sets: a list of base, draft or expansion:<id>")
    variables, effects = check_game(bundle.get("game"), problems)
    element_ids = set()
    for i, element in enumerate(bundle.get("elements") or []):
        at = f"elements.{i}"
        if not check_keys(element, {"id", "name", "kind", "set", "description", "fields", "cards"}, at, problems,
                          ("id", "name", "fields")):
            continue
        if not (isinstance(element["id"], str) and GAME_ID_RE.match(element["id"])) or element["id"] in element_ids:
            problems.append(f"{at}.id: bad or repeated element id")
        element_ids.add(element["id"])
        if not is_label(element.get("name")):
            problems.append(f"{at}.name: a label of 1-80 characters")
        if element.get("kind", "cards") not in ELEMENT_KINDS:
            problems.append(f"{at}.kind: one of {sorted(ELEMENT_KINDS)}")
        if not SET_RE.match(str(element.get("set", "base"))):
            problems.append(f"{at}.set: bad set")
        fields = {}
        for j, f in enumerate(element["fields"]):
            fat = f"{at}.fields.{j}"
            if not check_keys(f, {"id", "label", "kind", "variable", "required", "range", "help"}, fat, problems,
                              ("id", "label", "kind")):
                continue
            fid = f["id"]
            if not (isinstance(fid, str) and FIELD_RE.match(fid)) or fid in RESERVED or fid in fields:
                problems.append(f"{fat}.id: bad or repeated field id {fid!r}")
            fields[fid] = f
            if not is_label(f.get("label")):
                problems.append(f"{fat}.label: a label of 1-80 characters")
            if f["kind"] not in FIELD_KINDS:
                problems.append(f"{fat}.kind: one of {sorted(FIELD_KINDS)}")
            if (f["kind"] in ("choice", "amounts")) != ("variable" in f):
                problems.append(f"{fat}.variable: required exactly for choice and amounts")
            elif "variable" in f and f["variable"] not in variables:
                problems.append(f"{fat}.variable: no dictionary {f['variable']!r}")
        card_ids = set()
        for j, card in enumerate(element.get("cards") or []):
            cat = f"{at}.cards.{j}"
            if not check_keys(card, {"id", "count", "set", "values"}, cat, problems, ("id",)):
                continue
            cid = card["id"]
            if not (isinstance(cid, str) and CARD_ID_RE.match(cid) and len(cid) <= 80) or cid in card_ids:
                problems.append(f"{cat}.id: bad or repeated card id {cid!r}")
            card_ids.add(cid)
            if not (is_int(card.get("count", 1)) and 0 <= card.get("count", 1) <= 999):
                problems.append(f"{cat}.count: a whole number 0-999")
            if "set" in card and not SET_RE.match(str(card["set"])):
                problems.append(f"{cat}.set: bad set")
            values = card.get("values", {})
            if not isinstance(values, dict):
                problems.append(f"{cat}.values: expected an object")
                continue
            for fid, v in values.items():
                vat = f"{cat} ({cid}).{fid}"
                f = fields.get(fid)
                if f is None:
                    problems.append(f"{vat}: unknown field")
                    continue
                keys = list((variables.get(f.get("variable")) or {}).get("values", {}))
                kind = f["kind"]
                if kind in ("text", "richtext", "value") and not isinstance(v, (str, int, float)):
                    problems.append(f"{vat}: must be text")
                elif kind == "number" and not is_number(v):
                    problems.append(f"{vat}: must be a number")
                elif kind == "choice" and v not in keys:
                    problems.append(f"{vat}: {v!r} is not one of {keys}")
                elif kind == "icons" and not all(
                    isinstance(x, str) and ICON_RE.match(x.split("|")[0]) for x in (v if isinstance(v, list) else [v])
                ):
                    problems.append(f"{vat}: icon names (lowercase letters, digits, _ or -)")
                elif kind == "amounts":
                    check_amounts(v, keys, vat, problems)
                elif kind == "effects":
                    check_effects_value(v, variables, effects, vat, problems)
    return problems


# --------------------------------------------------------------------- main


def main(argv=None):
    ap = argparse.ArgumentParser(description="Convert civ-draft cards to and from a card-forge game bundle.")
    sub = ap.add_subparsers(dest="command", required=True)
    to = sub.add_parser("to-bundle", help="data/cards.json + dictionary -> bundle.json")
    to.add_argument("dictionary", help="theme dictionary (JSON, or YAML with PyYAML)")
    to.add_argument("-o", "--output", help="bundle.json to write (default: stdout)")
    back = sub.add_parser("from-bundle", help="bundle.json -> cards.json")
    back.add_argument("bundle", help="card-forge game bundle (JSON)")
    back.add_argument("-o", "--output", help="cards.json to write (default: stdout)")
    args = ap.parse_args(argv)

    registry = read_json(DATA_DIR / "resources.json")
    if args.command == "to-bundle":
        cards = read_json(DATA_DIR / "cards.json")
        bundle, missing, notes = to_bundle(cards, registry, load_dictionary(args.dictionary))
        problems = check_bundle(bundle)
        if problems:
            fail(problems, "the generated bundle does not match the card-forge format")
        for entry in sorted(missing):
            print(f"cardforge_bundle: missing dictionary entry {entry} (using the English key)", file=sys.stderr)
        for note in notes:
            print(f"cardforge_bundle: {note}", file=sys.stderr)
        write_text(args.output, json.dumps(bundle, indent=2, ensure_ascii=False) + "\n")
        n = len(bundle["elements"][0]["cards"])
        print(f"cardforge_bundle: wrote {n} cards to {args.output or 'stdout'}", file=sys.stderr)
    else:
        bundle = read_json(args.bundle)
        problems = check_bundle(bundle)
        if problems:
            fail(problems, f"{args.bundle} is not a valid card-forge game bundle")
        cards = from_bundle(bundle, registry)
        write_text(args.output, cards_json(cards))
        print(f"cardforge_bundle: wrote {len(cards)} cards to {args.output or 'stdout'}", file=sys.stderr)


if __name__ == "__main__":
    main()
