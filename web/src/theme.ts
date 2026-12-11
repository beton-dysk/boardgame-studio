// Join engine ids to card-forge deck cards. Pure functions, no DOM.
//
// The decks are those of the card-forge game (GAME_DECKS).
//
// - Building cards (`cards` deck): one card per copy with the id
//   `<key slug>-<roman age, lowercase>-<min players>` (deckCardId).
// - Wonder boards (`wonders` deck): card id `<wonder key slug>-<a|b>`.
// - Tokens (`tokens` deck): coin-1, coin-3, victory-1/3/5, defeat-1.

import type { CardDef, WonderDef } from './types';

/** Fields of a building deck card that the join reads. */
export interface DeckCard {
  id: string;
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

/** The game's decks; rejects when one of them does not load (the client then shows its text rendering). */
export async function chooseDecks<T>(load: (id: string) => Promise<T>): Promise<{ decks: DeckSet; cards: T }> {
  const [cards] = await Promise.all([load(GAME_DECKS.cards), load(GAME_DECKS.wonders), load(GAME_DECKS.tokens)]);
  return { decks: GAME_DECKS, cards };
}

/** The style to show for a stored preference: itself, else the first one. */
export function resolveStyle(stored: string, styles: readonly { id: string }[]): string {
  const has = (id: string | undefined) => styles.some((s) => s.id === id);
  if (has(stored)) return stored;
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

/**
 * Deterministic deck card id of one copy of an engine card, e.g.
 * `timber-yard-i-3` (same rule as tools/cardforge_bundle.py).
 */
export function deckCardId(c: CardDef, players: number): string {
  return `${slug(c.key)}-${romanAge(c.age).toLowerCase()}-${players}`;
}

/** The deck card for an engine card: the one with the deterministic id of its lowest copy, else `null`. */
export function deckCardFor(c: CardDef, deckCards: readonly DeckCard[]): DeckCard | null {
  if (!c.min_players.length) return null;
  const id = deckCardId(c, Math.min(...c.min_players));
  return deckCards.find((d) => d.id === id) ?? null;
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
