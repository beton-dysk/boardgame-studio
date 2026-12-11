import { describe, expect, it } from 'vitest';
import { CARDS, WONDERS } from './data';
import {
  buildCardIndex,
  coinTokens,
  deckCardFor,
  deckCardId,
  militaryTokens,
  slug,
  wonderCardId,
  type DeckCard,
  chooseDecks,
  GAME_DECKS,
  resolveStyle,
} from './theme';
import type { CardDef } from './types';

const def = (over: Partial<CardDef>): CardDef => ({
  id: 0,
  key: 'Lumber Yard',
  age: 1,
  min_players: [3, 4],
  category: 'raw',
  cost: {},
  chain_to: [],
  effects: [],
  ...over,
});

describe('slug', () => {
  it('lowercases and turns non-alphanumerics into dashes', () => {
    expect(slug('Lumber Yard')).toBe('lumber-yard');
    expect(slug("Craftsmen's  Guild")).toBe('craftsmen-s-guild');
    expect(slug('  Statue of Zeus ')).toBe('statue-of-zeus');
    expect(slug('Pyramids-of-Giza')).toBe('pyramids-of-giza');
  });
});

describe('deckCardFor', () => {
  it('builds the deterministic id of a copy', () => {
    expect(deckCardId(def({ key: 'Timber Yard', age: 1 }), 3)).toBe('timber-yard-i-3');
    expect(deckCardId(def({ key: "Craftsmen's Guild", age: 3 }), 5)).toBe('craftsmen-s-guild-iii-5');
  });

  it('uses the lowest copy of the engine card', () => {
    const deck: DeckCard[] = [{ id: 'sawmill-ii-4' }, { id: 'sawmill-ii-3' }];
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [3, 4] }), deck)?.id).toBe('sawmill-ii-3');
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [4] }), deck)?.id).toBe('sawmill-ii-4');
  });

  it('returns null for an unknown key', () => {
    expect(deckCardFor(def({ key: 'Nothing Here' }), [{ id: 'sawmill-ii-3' }])).toBeNull();
  });

  it('maps every engine card of a deck by id', () => {
    // One card per copy, deterministic ids.
    const full: DeckCard[] = CARDS.flatMap((c) => c.min_players.map((n) => ({ id: deckCardId(c, n) })));
    const index = buildCardIndex(CARDS, full);
    expect(index.size).toBe(CARDS.length);
    for (const c of CARDS) {
      expect(index.get(c.id)!.id).toBe(deckCardId(c, Math.min(...c.min_players)));
    }
  });
});

describe('wonderCardId', () => {
  it('uses the key slug and the side letter', () => {
    const w = WONDERS[0];
    expect(wonderCardId(w, 0)).toBe(`${slug(w.key)}-a`);
    expect(wonderCardId(w, 1)).toBe(`${slug(w.key)}-b`);
  });
});

describe('tokens', () => {
  it('splits coins into 3s and 1s', () => {
    expect(coinTokens(0)).toEqual([]);
    expect(coinTokens(7)).toEqual([
      { token: 'coin-3', count: 2 },
      { token: 'coin-1', count: 1 },
    ]);
  });

  it('shows victories as the fewest tokens and keeps defeats', () => {
    expect(militaryTokens(9, 2)).toEqual([
      { token: 'victory-5', count: 1 },
      { token: 'victory-3', count: 1 },
      { token: 'victory-1', count: 1 },
      { token: 'defeat-1', count: 2 },
    ]);
    expect(militaryTokens(0, 0)).toEqual([]);
  });
});

describe('chooseDecks', () => {
  const published = (ids: string[]) => (id: string) =>
    ids.includes(id) ? Promise.resolve(id) : Promise.reject(new Error(`unknown deck ${id}`));
  const game = Object.values(GAME_DECKS) as string[];

  it('uses the game decks when they are published', async () => {
    await expect(chooseDecks(published(game))).resolves.toEqual({ decks: GAME_DECKS, cards: GAME_DECKS.cards });
  });

  it('rejects when a game deck is missing', async () => {
    await expect(chooseDecks(published(game.slice(0, 2)))).rejects.toThrow();
    await expect(chooseDecks(published([]))).rejects.toThrow();
  });
});

describe('resolveStyle', () => {
  const styles = (...ids: string[]) => ids.map((id) => ({ id }));

  it('keeps a known style, else takes the first', () => {
    expect(resolveStyle('anime', styles('podstawowy', 'anime'))).toBe('anime');
    expect(resolveStyle('', styles('podstawowy', 'anime'))).toBe('podstawowy');
    expect(resolveStyle('basic', styles('neotokyo', 'podstawowy'))).toBe('neotokyo');
    expect(resolveStyle('gone', [])).toBe('');
  });
});
