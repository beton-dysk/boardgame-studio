import { describe, expect, it } from 'vitest';
import { CARDS, WONDERS } from './data';
import {
  buildCardIndex,
  coinTokens,
  deckCardFor,
  deckCardId,
  militaryTokens,
  romanAge,
  slug,
  wonderCardId,
  type DeckCard,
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

describe('deckCardFor fallback (effect/age/players)', () => {
  const deck: DeckCard[] = [
    { id: 'i-lumber-yard-3', effect: 'lumber-yard', age: 'I', players: '3+' },
    { id: 'i-lumber-yard-4', effect: 'lumber-yard', age: 'I', players: '4+' },
    { id: 'ii-sawmill-3', effect: 'sawmill', age: 'II', players: '3+' },
    { id: 'ii-sawmill-4', effect: 'sawmill', age: 'II', players: '4+' },
    { id: 'ii-baths-6', effect: 'baths', age: 'II', players: '6+' },
    { id: 'i-baths-3', effect: 'baths', age: 'I', players: '3+' },
  ];

  it('joins by effect slug and picks the lowest matching copy', () => {
    expect(deckCardFor(def({}), deck)?.id).toBe('i-lumber-yard-3');
  });

  it('prefers the copy whose players value is listed in min_players', () => {
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [4] }), deck)?.id).toBe('ii-sawmill-4');
  });

  it('requires the age to match before falling back', () => {
    expect(deckCardFor(def({ key: 'Baths', age: 1, min_players: [3] }), deck)?.id).toBe('i-baths-3');
    expect(deckCardFor(def({ key: 'Baths', age: 2, min_players: [7] }), deck)?.id).toBe('ii-baths-6');
    expect(deckCardFor(def({ key: 'Baths', age: 3, min_players: [3] }), deck)?.id).toBe('ii-baths-6');
  });

  it('returns null for an unknown key', () => {
    expect(deckCardFor(def({ key: 'Nothing Here' }), deck)).toBeNull();
  });

  it('maps every engine card to a distinct copy of a full deck', () => {
    // A synthetic deck shaped like the published one: one card per copy.
    const full: DeckCard[] = CARDS.flatMap((c) =>
      c.min_players.map((n) => ({
        id: `${romanAge(c.age).toLowerCase()}-${slug(c.key)}-${n}`,
        effect: slug(c.key),
        age: romanAge(c.age),
        players: `${n}+`,
      })),
    );
    const index = buildCardIndex(CARDS, full);
    expect(index.size).toBe(CARDS.length);
    const ids = new Set([...index.values()].map((d) => d.id));
    expect(ids.size).toBe(CARDS.length);
    for (const c of CARDS) {
      const d = index.get(c.id)!;
      expect(d.effect).toBe(slug(c.key));
      expect(d.age).toBe(romanAge(c.age));
      expect(d.players).toBe(`${Math.min(...c.min_players)}+`);
    }
  });
});

describe('deckCardFor with generated ids', () => {
  it('builds the deterministic id of a copy', () => {
    expect(deckCardId(def({ key: 'Timber Yard', age: 1 }), 3)).toBe('timber-yard-i-3');
    expect(deckCardId(def({ key: "Craftsmen's Guild", age: 3 }), 5)).toBe('craftsmen-s-guild-iii-5');
  });

  it('looks the deck card up by id first, whatever its other fields say', () => {
    const deck: DeckCard[] = [
      { id: 'lumber-yard-i-3-old', effect: 'lumber-yard', age: 'I', players: '3+' },
      { id: 'lumber-yard-i-3', effect: 'renamed', age: 'I', players: '3+' },
    ];
    expect(deckCardFor(def({}), deck)?.id).toBe('lumber-yard-i-3');
  });

  it('uses the lowest copy of the engine card', () => {
    const deck: DeckCard[] = [
      { id: 'sawmill-ii-4' },
      { id: 'sawmill-ii-3' },
    ];
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [3, 4] }), deck)?.id).toBe('sawmill-ii-3');
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [4] }), deck)?.id).toBe('sawmill-ii-4');
  });

  it('falls back to the effect match when no id matches', () => {
    const deck: DeckCard[] = [{ id: 'legacy-card', effect: 'sawmill', age: 'II', players: '3+' }];
    expect(deckCardFor(def({ key: 'Sawmill', age: 2, min_players: [3] }), deck)?.id).toBe('legacy-card');
  });

  it('maps every engine card of a generated deck by id', () => {
    // Shaped like gen_deck.py output: one card per copy, deterministic ids.
    const full: DeckCard[] = CARDS.flatMap((c) =>
      c.min_players.map((n) => ({ id: deckCardId(c, n), effect: slug(c.key), age: romanAge(c.age), players: `${n}+` })),
    );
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
