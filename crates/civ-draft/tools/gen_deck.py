#!/usr/bin/env python3
"""Generate a card-forge deck (deck.yaml) of the civ-draft building cards.

Usage:
    python3 -I crates/civ-draft/tools/gen_deck.py DICTIONARY [-o deck.yaml]

Joins crates/civ-draft/data/cards.json and data/resources.json with a theme
dictionary (JSON, or YAML when PyYAML is installed). The dictionary holds all
theme text: card names, resource and symbol labels and icon names, category
labels, other labels and one rich-text template per effect type. The real
dictionary lives in the private card-forge library and is NEVER committed;
tools/fixtures/dictionary.json is a neutral placeholder used by the tests.

Dictionary layout (every section is optional):

    deck:        header copied to the top of the deck (name, template, lang, ...)
    cards:       {card key: name}
    resources:   {resource name: {label, icon}}      (coin included)
    symbols:     {science symbol: {label, icon}}
    categories:  {category: label}
    labels:      {side / scope / counter kind: label}
    effects:     {effect type: template}   (plus `produce_untradeable`)

Templates use `{field}` placeholders, filled per effect:

    produce            {options}      alternatives joined with ' / '
    points             {points}
    coins              {coins}
    shields            {shields}
    science            {symbol}
    science_choice     {symbols}      all symbols joined with ' / '
    trade_discount     {resources} {sides}
    coins_per          {coins} {counter} {scope}
    points_per         {points} {counter} {scope}

Icon placeholders ({options}, {symbol}, {symbols}, {resources}) render as
card-forge icons (`:wood:`, `:wood|2:`); the same name with `_text` appended
renders the labels instead. A `produce` effect with `tradeable: false` uses
the `produce_untradeable` template when the dictionary has one.

The deck holds one card per copy (one per `min_players` value) with the
deterministic id `<slug(key)>-<roman age, lowercase>-<min players>`, e.g.
`timber-yard-i-3`, and the fields `effect` (key slug), `age` (I/II/III),
`players` ('3+'), `category`, `name`, `cost` (row items such as
[coin, 'wood|2']) and, when not empty, `produce` and `effects` (rich text).
Missing dictionary entries fall back to the English key (or a plain
rendering for effects) and are reported on stderr. Output is deterministic.
"""

import argparse
import json
import re
import sys
from pathlib import Path

DATA_DIR = Path(__file__).resolve().parent.parent / "data"
ROMAN = ["I", "II", "III"]
ALT = " / "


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
            sys.exit("gen_deck: reading a YAML dictionary needs PyYAML (or pass a JSON file)")
        data = yaml.safe_load(text)
    else:
        data = json.loads(text)
    if not isinstance(data, dict):
        sys.exit(f"gen_deck: {path}: the dictionary must be a mapping")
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


def icon_item(name, amount):
    return name if amount == 1 else f"{name}|{amount}"


def bundle(theme, options):
    """Produce options: icons per bundle, alternatives joined with ' / '."""
    icons = ALT.join(
        "".join(f":{icon_item(theme.icon('resources', r), n)}:" for r, n in opt.items())
        for opt in options
    )
    text = ALT.join(
        " + ".join(
            theme.label("resources", r) if n == 1 else f"{n} {theme.label('resources', r)}"
            for r, n in opt.items()
        )
        for opt in options
    )
    return icons, text


def icons(theme, section, names):
    return (
        ALT.join(f":{theme.icon(section, n)}:" for n in names),
        ALT.join(theme.label(section, n) for n in names),
    )


def counter_label(theme, counter):
    if counter.get("kind") == "cards":
        return ALT.join(theme.label("categories", c) for c in counter.get("categories", []))
    return theme.label("labels", counter.get("kind", ""))


def fields_of(theme, effect, symbols):
    """Placeholder values of one effect."""
    f = {
        k: str(v)
        for k, v in effect.items()
        if isinstance(v, (int, str)) and not isinstance(v, bool)
    }
    t = effect["type"]
    if t == "produce":
        f["options"], f["options_text"] = bundle(theme, effect["options"])
    elif t == "science":
        f["symbol"], f["symbol_text"] = icons(theme, "symbols", [effect["symbol"]])
    elif t == "science_choice":
        f["symbols"], f["symbols_text"] = icons(theme, "symbols", symbols)
    elif t == "trade_discount":
        f["resources"], f["resources_text"] = icons(theme, "resources", effect["resources"])
        f["sides"] = ALT.join(theme.label("labels", s) for s in effect["sides"])
    if "counter" in effect:
        f["counter"] = counter_label(theme, effect["counter"])
    if "scope" in effect:
        f["scope"] = theme.label("labels", effect["scope"])
    return f


def render(theme, effect, symbols):
    f = fields_of(theme, effect, symbols)
    variant = "produce_untradeable" if effect.get("tradeable") is False else None
    template = theme.template(effect["type"], variant)
    if template is None:
        # Fallback: the effect type and its values, e.g. "points: 2".
        values = [v for k, v in f.items() if k != "type" and not k.endswith("_text")]
        return " ".join([f"{effect['type']}:", *values]) if values else effect["type"]

    def sub(m):
        name = m.group(1)
        if name not in f:
            theme.missing.add(f"effects.{effect['type']}:{{{name}}}")
            return m.group(0)
        return f[name]

    return re.sub(r"\{([a-z_]+)\}", sub, template)


def build(cards, registry, dictionary):
    theme = Theme(dictionary)
    order = list(registry["resources"])
    symbols = registry["symbols"]
    out = []
    for card in sorted(cards, key=lambda c: c["id"]):
        cost = [
            icon_item(theme.icon("resources", r), card["cost"][r])
            for r in order
            if card["cost"].get(r)
        ]
        produce = [render(theme, e, symbols) for e in card["effects"] if e["type"] == "produce"]
        effects = [render(theme, e, symbols) for e in card["effects"] if e["type"] != "produce"]
        common = {
            "effect": slug(card["key"]),
            "age": ROMAN[card["age"] - 1],
            "category": theme.label("categories", card["category"]),
            "name": theme.label("cards", card["key"]),
            "cost": cost,
        }
        if produce:
            common["produce"] = "\n".join(produce)
        if effects:
            common["effects"] = "\n".join(effects)
        for n in sorted(card["min_players"]):
            entry = {"id": card_id(card, n), **common, "players": f"{n}+"}
            out.append(entry)
    ids = [c["id"] for c in out]
    if len(set(ids)) != len(ids):
        sys.exit("gen_deck: duplicate card ids")
    return out, theme.missing


def scalar(value):
    """A YAML scalar or flow collection; JSON is valid YAML, so json.dumps quotes safely."""
    return json.dumps(value, ensure_ascii=False)


FIELD_ORDER = ["id", "effect", "age", "players", "category", "name", "cost", "produce", "effects"]


def to_yaml(header, cards):
    lines = ["# Generated by crates/civ-draft/tools/gen_deck.py. Do not edit by hand."]
    for k, v in header.items():
        if k != "cards":
            lines.append(f"{k}: {scalar(v)}")
    lines.append("cards:")
    for card in cards:
        first = True
        for k in FIELD_ORDER:
            if k in card:
                lines.append(f"{'  - ' if first else '    '}{k}: {scalar(card[k])}")
                first = False
    return "\n".join(lines) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser(description="Generate a card-forge deck of the civ-draft cards.")
    ap.add_argument("dictionary", help="theme dictionary (JSON, or YAML with PyYAML)")
    ap.add_argument("-o", "--output", help="deck.yaml to write (default: stdout)")
    args = ap.parse_args(argv)

    cards = json.loads((DATA_DIR / "cards.json").read_text(encoding="utf-8"))
    registry = json.loads((DATA_DIR / "resources.json").read_text(encoding="utf-8"))
    dictionary = load_dictionary(args.dictionary)
    deck, missing = build(cards, registry, dictionary)
    text = to_yaml(dictionary.get("deck") or {}, deck)

    for entry in sorted(missing):
        print(f"gen_deck: missing dictionary entry {entry} (using the English key)", file=sys.stderr)
    if args.output:
        Path(args.output).write_text(text, encoding="utf-8", newline="\n")
        print(f"gen_deck: wrote {len(deck)} cards to {args.output}", file=sys.stderr)
    else:
        sys.stdout.flush()
        sys.stdout.buffer.write(text.encode("utf-8"))


if __name__ == "__main__":
    main()
