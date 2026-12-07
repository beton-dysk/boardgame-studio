// Join engine ids to card-forge deck cards. Pure functions, no DOM.
//
// The decks are those of the card-forge game (GAME_DECKS), or the legacy ones
// (LEGACY_DECKS) when the game's decks are not published (chooseDecks).
//
// - Building cards (`cards` deck): decks written by
//   crates/civ-draft/tools/gen_deck.py hold one card per copy with the id
//   `<key slug>-<roman age, lowercase>-<min players>` (deckCardId). Older decks
//   are joined on the `effect` field (= key slug); when the deck holds several
//   copies, the one whose `age` ('I'/'II'/'III') and `players` ('3+', '4+', …)
//   match wins.
// - Wonder boards (`wonders` deck): card id `<wonder key slug>-<a|b>`.
// - Tokens (`tokens` deck): coin-1, coin-3, victory-1/3/5, defeat-1.

import type { CardDef, WonderDef } from './types';

/** Fields of a building deck card that the join reads. */
export interface DeckCard {
  id: string;
  effect?: string;
  age?: string;
  players?: string;
  name?: string;
  [field: string]: unknown;
}

export interface DeckSet {
  cards: string;
  wonders: string;
  tokens: string;
}

export const GAME_DECKS: DeckSet = {
  cards: 'dziewiec-twarzy-grupy-buildings',
  wonders: 'dziewiec-twarzy-grupy-wonders',
  tokens: 'dziewiec-twarzy-grupy-tokens',
};
export const LEGACY_DECKS: DeckSet = { cards: '9tg', wonders: '9tg-wonders', tokens: '9tg-tokens' };

/**
 * The deck set to use: the game's decks when all three load, else the legacy
 * ones (never a mix, their style ids differ). Rejects when neither loads.
 */
export async function chooseDecks<T>(load: (id: string) => Promise<T>): Promise<{ decks: DeckSet; cards: T }> {
  const loadSet = async (decks: DeckSet) => {
    const [cards] = await Promise.all([load(decks.cards), load(decks.wonders), load(decks.tokens)]);
    return { decks, cards };
  };
  try {
    return await loadSet(GAME_DECKS);
  } catch {
    return loadSet(LEGACY_DECKS);
  }
}

/** The same style under its other id (legacy decks say 'basic', the game's decks 'podstawowy'). */
const STYLE_ALIASES: Record<string, string> = { basic: 'podstawowy', podstawowy: 'basic' };

/** The style to show for a stored preference: itself, its alias, else the first one. */
export function resolveStyle(stored: string, styles: readonly { id: string }[]): string {
  const has = (id: string | undefined) => styles.some((s) => s.id === id);
  if (has(stored)) return stored;
  if (has(STYLE_ALIASES[stored])) return STYLE_ALIASES[stored];
  return styles[0]?.id ?? '';
}

/** Lowercase, every run of non-alphanumerics becomes one '-', no '-' at the ends. */
export function slug(key: string): string {
  return key
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

const ROMAN = ['I', 'II', 'III'];

export function romanAge(age: number): string {
  return ROMAN[age - 1] ?? String(age);
}

/** '4+' → 4; anything else → NaN. */
function minPlayers(players: string | undefined): number {
  const m = /^\s*(\d+)\s*\+?\s*$/.exec(players ?? '');
  return m ? Number(m[1]) : NaN;
}

/**
 * Deterministic deck card id of one copy of an engine card, e.g.
 * `timber-yard-i-3` (same rule as tools/gen_deck.py).
 */
export function deckCardId(c: CardDef, players: number): string {
  return `${slug(c.key)}-${romanAge(c.age).toLowerCase()}-${players}`;
}

/**
 * The deck card for an engine card. First the deterministic id of its lowest
 * copy (deckCardId), then, for older decks: same effect, age and a
 * `players` value listed in the engine card's `min_players` (the lowest such
 * copy, so the choice is stable), then same effect and age, then same effect.
 * `null` when the deck has no card with this effect.
 */
export function deckCardFor(c: CardDef, deckCards: readonly DeckCard[]): DeckCard | null {
  if (c.min_players.length) {
    const id = deckCardId(c, Math.min(...c.min_players));
    const byId = deckCards.find((d) => d.id === id);
    if (byId) return byId;
  }
  const effect = slug(c.key);
  const same = deckCards.filter((d) => d.effect === effect);
  if (same.length === 0) return null;
  const age = romanAge(c.age);
  const sameAge = same.filter((d) => d.age === age);
  const exact = sameAge
    .map((d) => ({ d, n: minPlayers(d.players) }))
    .filter(({ n }) => c.min_players.includes(n))
    .sort((a, b) => a.n - b.n);
  if (exact.length) return exact[0].d;
  return sameAge[0] ?? same[0];
}

/** Index of engine card id → deck card id, built once per loaded deck. */
export function buildCardIndex(cards: readonly CardDef[], deckCards: readonly DeckCard[]): Map<number, DeckCard> {
  const index = new Map<number, DeckCard>();
  for (const c of cards) {
    const d = deckCardFor(c, deckCards);
    if (d) index.set(c.id, d);
  }
  return index;
}

/** Deck card id of a wonder board side (0 = A, 1 = B). */
export function wonderCardId(w: WonderDef, side: number): string {
  return `${slug(w.key)}-${side === 1 ? 'b' : 'a'}`;
}

export interface TokenStack {
  token: string;
  count: number;
}

/** Coins as coin-3 and coin-1 tokens. */
export function coinTokens(coins: number): TokenStack[] {
  const out: TokenStack[] = [];
  const threes = Math.floor(Math.max(0, coins) / 3);
  const ones = Math.max(0, coins) - threes * 3;
  if (threes) out.push({ token: 'coin-3', count: threes });
  if (ones) out.push({ token: 'coin-1', count: ones });
  return out;
}

/**
 * Military tokens. The view only carries the sum of victory tokens, so it is
 * shown as the fewest 5/3/1 tokens of the same value, plus the defeat tokens.
 */
export function militaryTokens(victories: number, defeats: number): TokenStack[] {
  const out: TokenStack[] = [];
  let rest = Math.max(0, victories);
  for (const v of [5, 3, 1]) {
    const n = Math.floor(rest / v);
    rest -= n * v;
    if (n) out.push({ token: `victory-${v}`, count: n });
  }
  if (defeats > 0) out.push({ token: 'defeat-1', count: defeats });
  return out;
}
