#!/usr/bin/env python3
"""Generate crates/civ-draft/data/cards.json from the card sheet CSV export.

Usage:
    python3 -I crates/civ-draft/tools/gen_cards.py [sheet.csv] [-o cards.json]

Without a CSV path the sheet is downloaded from SHEET_URL. Only the rules
columns are read (age, min players, card name, category, costs, chains). The
theme columns (`Nasza_Nazwa`, image columns) are ignored and never written.

The sheet carries no card effects: they come from EFFECTS below, authored from
the first-edition rules. Rows that differ from the first edition are fixed by
the explicit override lists below; every override is reported on stderr.

Resources and science symbols are written by name; the names come from
crates/civ-draft/data/resources.json (see crates/civ-draft/README.md).
Costs are sparse maps in registry order (`{}` = free), `produce` lists its
alternative `options`, and `chain_from` is not written (the loader derives it
from `chain_to`).
"""

import argparse
import csv
import io
import json
import sys
import urllib.request
from pathlib import Path

SHEET_URL = (
    "https://docs.google.com/spreadsheets/d/1h8DTdbpiPC_9-kyTxsXGCP27r1qPDQMsxB5CxM1YSUc"
    "/export?format=csv&gid=0"
)

REGISTRY_PATH = Path(__file__).resolve().parent.parent / "data" / "resources.json"

# Sheet cost columns by resource name (coins included).
COST_COLUMNS = {
    "coin": "Koszt_Monety",
    "wood": "Koszt_Drewno",
    "clay": "Koszt_Glinianki",
    "stone": "Koszt_Kamien",
    "ore": "Koszt_Ruda",
    "glass": "Koszt_Szklo",
    "loom": "Koszt_Tkanina",
    "papyrus": "Koszt_Papirus",
}
WOOD, CLAY, STONE, ORE = "wood", "clay", "stone", "ore"
GLASS, LOOM, PAPYRUS = "glass", "loom", "papyrus"
RAW = [WOOD, CLAY, STONE, ORE]
MANUFACTURED = [GLASS, LOOM, PAPYRUS]
COMPASS, GEAR, TABLET = "compass", "gear", "tablet"

CATEGORIES = {
    "Surowce": "raw",
    "Towary": "manufactured",
    "Cywilna": "civilian",
    "Handlowa": "commercial",
    "Militarna": "military",
    "Naukowa": "scientific",
    "Gildia": "guild",
}
AGES = {"I": 1, "II": 2, "III": 3}

# --- Overrides: sheet rows that differ from the first edition -----------------

# Rows dropped entirely, as (age, card name, min players).
EXCLUDE_ROWS = {
    # First edition: Circus is 4+, 5+, 6+ only. The 3+ row would make the
    # 3-player Age III deck 22 cards instead of 21.
    ("III", "Circus", "3+"): "first edition has no 3+ Circus (only 4+, 5+, 6+)",
}

# Min-player values replaced, as (age, card name, sheet value) -> first-edition value.
MIN_PLAYERS_FIX = {
    # First edition: Training Ground is 4+, 6+, 7+. The sheet's 3+/5+/7+ gives
    # a 22-card 3-player Age II deck and a 6-card 4-player increment.
    ("II", "Training Ground", "3+"): ("4+", "first edition Training Ground is 4+, 6+, 7+"),
    ("II", "Training Ground", "5+"): ("6+", "first edition Training Ground is 4+, 6+, 7+"),
}

# Resource costs replaced, as (age, card name) -> {resource name: count}.
COST_FIX = {
    # First edition Arsenal costs 2 wood, 1 ore, 1 loom (the sheet has 2 ore).
    ("III", "Arsenal"): ({ORE: 1}, "first edition Arsenal costs 2 wood + 1 ore + 1 loom"),
}


# --- Effects, authored from the first-edition rules ---------------------------


def produce(*resources, amount=1, tradeable=True):
    """One unit bundle per alternative: produce(STONE, WOOD) = stone or wood."""
    effect = {"type": "produce", "options": [{r: amount} for r in resources]}
    if not tradeable:
        effect["tradeable"] = False
    return effect


def points(n):
    return {"type": "points", "points": n}


def coins(n):
    return {"type": "coins", "coins": n}


def shields(n):
    return {"type": "shields", "shields": n}


def science(symbol):
    return {"type": "science", "symbol": symbol}


def trade_discount(resources, sides):
    return {"type": "trade_discount", "resources": resources, "sides": sides}


def cards(*categories):
    return {"kind": "cards", "categories": list(categories)}


STAGES = {"kind": "wonder_stages"}
DEFEATS = {"kind": "defeat_tokens"}


def coins_per(counter, scope, n):
    return {"type": "coins_per", "counter": counter, "scope": scope, "coins": n}


def points_per(counter, scope, n):
    return {"type": "points_per", "counter": counter, "scope": scope, "points": n}


EFFECTS = {
    # Raw materials (brown)
    "Lumber Yard": [produce(WOOD)],
    "Stone Pit": [produce(STONE)],
    "Clay Pool": [produce(CLAY)],
    "Ore Vein": [produce(ORE)],
    "Tree Farm": [produce(WOOD, CLAY)],
    "Excavation": [produce(STONE, CLAY)],
    "Clay Pit": [produce(CLAY, ORE)],
    "Timber Yard": [produce(STONE, WOOD)],
    "Forest Cave": [produce(WOOD, ORE)],
    "Mine": [produce(ORE, STONE)],
    "Sawmill": [produce(WOOD, amount=2)],
    "Quarry": [produce(STONE, amount=2)],
    "Brickyard": [produce(CLAY, amount=2)],
    "Foundry": [produce(ORE, amount=2)],
    # Manufactured goods (grey)
    "Loom": [produce(LOOM)],
    "Glassworks": [produce(GLASS)],
    "Press": [produce(PAPYRUS)],
    # Civilian (blue)
    "Pawnshop": [points(3)],
    "Baths": [points(3)],
    "Altar": [points(2)],
    "Theatre": [points(2)],
    "Aqueduct": [points(5)],
    "Temple": [points(3)],
    "Statue": [points(4)],
    "Courthouse": [points(4)],
    "Pantheon": [points(7)],
    "Gardens": [points(5)],
    "Town Hall": [points(6)],
    "Palace": [points(8)],
    "Senate": [points(6)],
    # Commercial (yellow)
    "Tavern": [coins(5)],
    "East Trading Post": [trade_discount(RAW, ["right"])],
    "West Trading Post": [trade_discount(RAW, ["left"])],
    "Marketplace": [trade_discount(MANUFACTURED, ["left", "right"])],
    "Forum": [produce(GLASS, LOOM, PAPYRUS, tradeable=False)],
    "Caravansery": [produce(WOOD, CLAY, STONE, ORE, tradeable=False)],
    "Vineyard": [coins_per(cards("raw"), "self_and_neighbours", 1)],
    "Bazaar": [coins_per(cards("manufactured"), "self_and_neighbours", 2)],
    "Haven": [coins_per(cards("raw"), "self", 1), points_per(cards("raw"), "self", 1)],
    "Lighthouse": [coins_per(cards("commercial"), "self", 1), points_per(cards("commercial"), "self", 1)],
    "Chamber of Commerce": [
        coins_per(cards("manufactured"), "self", 2),
        points_per(cards("manufactured"), "self", 2),
    ],
    "Arena": [coins_per(STAGES, "self", 3), points_per(STAGES, "self", 1)],
    # Military (red)
    "Stockade": [shields(1)],
    "Barracks": [shields(1)],
    "Guard Tower": [shields(1)],
    "Walls": [shields(2)],
    "Training Ground": [shields(2)],
    "Stables": [shields(2)],
    "Archery Range": [shields(2)],
    "Fortifications": [shields(3)],
    "Circus": [shields(3)],
    "Arsenal": [shields(3)],
    "Siege Workshop": [shields(3)],
    # Scientific (green)
    "Apothecary": [science(COMPASS)],
    "Workshop": [science(GEAR)],
    "Scriptorium": [science(TABLET)],
    "Dispensary": [science(COMPASS)],
    "Laboratory": [science(GEAR)],
    "Library": [science(TABLET)],
    "School": [science(TABLET)],
    "Lodge": [science(COMPASS)],
    "Observatory": [science(GEAR)],
    "University": [science(TABLET)],
    "Academy": [science(COMPASS)],
    "Study": [science(GEAR)],
    # Guilds (purple)
    "Workers Guild": [points_per(cards("raw"), "neighbours", 1)],
    "Craftsmens Guild": [points_per(cards("manufactured"), "neighbours", 2)],
    "Traders Guild": [points_per(cards("commercial"), "neighbours", 1)],
    "Philosophers Guild": [points_per(cards("scientific"), "neighbours", 1)],
    "Spies Guild": [points_per(cards("military"), "neighbours", 1)],
    "Magistrates Guild": [points_per(cards("civilian"), "neighbours", 1)],
    "Strategists Guild": [points_per(DEFEATS, "neighbours", 1)],
    "Shipowners Guild": [points_per(cards("raw", "manufactured", "guild"), "self", 1)],
    "Scientists Guild": [{"type": "science_choice"}],
    "Builders Guild": [points_per(STAGES, "self_and_neighbours", 1)],
}


def read_rows(path):
    if path:
        with open(path, encoding="utf-8", newline="") as f:
            text = f.read()
    else:
        with urllib.request.urlopen(SHEET_URL, timeout=60) as resp:  # noqa: S310 (fixed https URL)
            text = resp.read().decode("utf-8")
    return list(csv.DictReader(io.StringIO(text)))


def as_int(value):
    value = (value or "").strip()
    return int(value) if value else 0


def load_registry():
    """Resource names in registry order and the science symbol names."""
    with open(REGISTRY_PATH, encoding="utf-8") as f:
        registry = json.load(f)
    return list(registry["resources"]), registry["symbols"]


def check_names(cards, resources, symbols):
    """Exit if a card uses a resource or symbol missing from the registry."""
    goods = [r for r in resources if r != "coin"]

    def check(names, known, what, card):
        for name in names:
            if name not in known:
                sys.exit(f"card {card['key']!r}: unknown {what} {name!r} (see {REGISTRY_PATH.name})")

    for card in cards:
        check(card["cost"], resources, "resource", card)
        for e in card["effects"]:
            if e["type"] == "produce":
                for option in e["options"]:
                    check(option, goods, "resource", card)
            elif e["type"] == "trade_discount":
                check(e["resources"], goods, "resource", card)
            elif e["type"] == "science":
                check([e["symbol"]], symbols, "science symbol", card)


def build(rows, resources):
    report = []
    cards = []  # ordered list of dicts
    by_age_key = {}
    for row in rows:
        age_label = row["Epoka"].strip()
        name = row["Nazwa_Karty"].strip()
        mp = row["Liczba_Graczy_Min"].strip()
        if not name:
            continue
        if (age_label, name, mp) in EXCLUDE_ROWS:
            report.append(f"excluded {age_label} {name} {mp}: {EXCLUDE_ROWS[(age_label, name, mp)]}")
            continue
        if (age_label, name, mp) in MIN_PLAYERS_FIX:
            new_mp, why = MIN_PLAYERS_FIX[(age_label, name, mp)]
            report.append(f"min players {age_label} {name} {mp} -> {new_mp}: {why}")
            mp = new_mp
        age = AGES[age_label]
        category = CATEGORIES[row["Kategoria"].strip()]
        amounts = {r: as_int(row[c]) for r, c in COST_COLUMNS.items()}
        if (age_label, name) in COST_FIX:
            fix, why = COST_FIX[(age_label, name)]
            amounts.update(fix)
        # Sparse, in registry order: a free card has {}.
        cost = {r: amounts[r] for r in resources if amounts.get(r)}
        free_from = [v.strip() for v in (row["Darmowa_Z_1"], row["Darmowa_Z_2"]) if v and v.strip()]
        gives = [v.strip() for v in (row["Daje_Darmowa_1"], row["Daje_Darmowa_2"]) if v and v.strip()]
        key = (age, name)
        if key not in by_age_key:
            if name not in EFFECTS:
                sys.exit(f"no effects authored for card {name!r}")
            card = {
                "id": len(cards),
                "key": name,
                "age": age,
                "min_players": [],
                "category": category,
                "cost": cost,
                "chain_from": free_from,
                "chain_to": gives,
                "effects": EFFECTS[name],
            }
            by_age_key[key] = card
            cards.append(card)
        card = by_age_key[key]
        if (card["category"], card["cost"], card["chain_from"], card["chain_to"]) != (
            category,
            cost,
            free_from,
            gives,
        ):
            sys.exit(f"inconsistent rows for {name} (age {age_label})")
        card["min_players"].append(int(mp.rstrip("+")))

    for (age_label, name), (_, why) in COST_FIX.items():
        report.append(f"cost {age_label} {name}: {why}")

    # Resolve chain names to ids: free_from points to an earlier age, chain_to to a later one.
    def resolve(name, ages):
        for age in ages:
            if (age, name) in by_age_key:
                return by_age_key[(age, name)]["id"]
        sys.exit(f"unknown chain card {name!r}")

    for card in cards:
        card["min_players"].sort()
        card["chain_from"] = [resolve(n, range(card["age"] - 1, 0, -1)) for n in card["chain_from"]]
        card["chain_to"] = [resolve(n, range(card["age"] + 1, 4)) for n in card["chain_to"]]
    for card in cards:
        for target in card["chain_to"]:
            if card["id"] not in cards[target]["chain_from"]:
                sys.exit(f"chain {card['key']} -> {cards[target]['key']} is one-sided")
    for card in cards:
        for source in card["chain_from"]:
            if card["id"] not in cards[source]["chain_to"]:
                sys.exit(f"chain {cards[source]['key']} -> {card['key']} is one-sided")
    # chain_from is checked against the sheet but not written: the loader
    # derives it from chain_to.
    for card in cards:
        del card["chain_from"]
    return cards, report


def check_counts(cards):
    """Return deck-size problems against the first edition (7 cards per player and age)."""
    problems = []
    guilds = sum(1 for c in cards if c["category"] == "guild")
    if guilds != 10:
        problems.append(f"expected 10 guilds, found {guilds}")
    for age in (1, 2, 3):
        for players in range(3, 8):
            n = sum(
                sum(1 for mp in c["min_players"] if mp <= players)
                for c in cards
                if c["age"] == age and c["category"] != "guild"
            )
            if age == 3:
                n += players + 2
            if n != 7 * players:
                problems.append(f"age {age}, {players} players: {n} cards, expected {7 * players}")
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("csv", nargs="?", help="sheet CSV export (downloaded when omitted)")
    parser.add_argument("-o", "--output", default="crates/civ-draft/data/cards.json")
    args = parser.parse_args()

    resources, symbols = load_registry()
    missing = set(COST_COLUMNS) ^ set(resources)
    if missing:
        sys.exit(f"COST_COLUMNS and {REGISTRY_PATH.name} disagree on {sorted(missing)}")
    cards, report = build(read_rows(args.csv), resources)
    check_names(cards, resources, symbols)
    problems = check_counts(cards)
    for line in report:
        print(f"override: {line}", file=sys.stderr)
    for line in problems:
        print(f"count mismatch: {line}", file=sys.stderr)
    if problems:
        sys.exit(1)
    with open(args.output, "w", encoding="utf-8", newline="\n") as f:
        f.write("[\n")
        f.write(",\n".join("  " + json.dumps(c, ensure_ascii=False) for c in cards))
        f.write("\n]\n")
    print(f"wrote {len(cards)} cards to {args.output}", file=sys.stderr)


if __name__ == "__main__":
    main()
