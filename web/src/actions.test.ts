import { describe, expect, it } from 'vitest';
import { buildStatus, choicesByCard, moveLabel, sameMove, toMove } from './actions';
import type { LegalMove } from './types';

// The example `legal` list of docs/protocol.md, plus a second trade option.
const legal: LegalMove[] = [
  { kind: 'build', card: 12, pay: 'trade', left: 0, right: 2, coins: 2 },
  { kind: 'build', card: 12, pay: 'trade', left: 1, right: 0, coins: 1 },
  { kind: 'build', card: 30, pay: 'chain', left: 0, right: 0, coins: 0 },
  { kind: 'wonder', card: 12, left: 0, right: 0, coins: 0 },
  { kind: 'wonder', card: 30, left: 0, right: 0, coins: 0 },
  { kind: 'discard', card: 12, coins: 0 },
  { kind: 'discard', card: 30, coins: 0 },
  { kind: 'discard', card: 7, coins: 0 },
];

describe('choicesByCard', () => {
  it('groups moves per card in hand order and keeps cards without moves', () => {
    const ch = choicesByCard(legal, [7, 12, 30, 4]);
    expect([...ch.keys()]).toEqual([7, 12, 30, 4]);
    expect(ch.get(4)).toEqual({ card: 4, build: [], wonder: [], discard: null, buildDiscard: null });
    expect(ch.get(7)!.build).toEqual([]);
    expect(ch.get(7)!.discard).toEqual({ kind: 'discard', card: 7, coins: 0 });
  });

  it('sorts payment options cheapest first', () => {
    const builds = choicesByCard(legal).get(12)!.build;
    expect(builds.map((b) => [b.left, b.right])).toEqual([
      [1, 0],
      [0, 2],
    ]);
  });

  it('marks chain, free, paid, trade and unbuildable cards', () => {
    const ch = choicesByCard(
      [
        ...legal,
        { kind: 'build', card: 5, pay: 'trade', left: 0, right: 0, coins: 1 },
        { kind: 'build', card: 6, pay: 'trade', left: 0, right: 0, coins: 0 },
        { kind: 'build', card: 6, pay: 'free', left: 0, right: 0, coins: 0 },
      ],
      [7],
    );
    expect(buildStatus(ch.get(30)!)).toBe('chain');
    expect(buildStatus(ch.get(6)!)).toBe('free');
    expect(buildStatus(ch.get(5)!)).toBe('paid');
    expect(buildStatus(ch.get(12)!)).toBe('trade');
    expect(buildStatus(ch.get(7)!)).toBe('none');
  });

  it('collects the special build-from-discard step', () => {
    const ch = choicesByCard([
      { kind: 'build_discard', card: 40, coins: 0 },
      { kind: 'build_discard', card: 41, coins: 0 },
    ]);
    expect([...ch.keys()]).toEqual([40, 41]);
    expect(ch.get(40)!.buildDiscard).toEqual({ kind: 'build_discard', card: 40, coins: 0 });
  });
});

describe('moves', () => {
  it('drops coins for act and compares moves', () => {
    expect(toMove(legal[0])).toEqual({ kind: 'build', card: 12, pay: 'trade', left: 0, right: 2 });
    expect(sameMove(legal[0], toMove(legal[0]))).toBe(true);
    expect(sameMove(legal[0], legal[1])).toBe(false);
    expect(sameMove(legal[3], { kind: 'wonder', card: 12, left: 0, right: 0 })).toBe(true);
    expect(sameMove(legal[5], legal[6])).toBe(false);
    expect(sameMove(null, legal[0])).toBe(false);
  });

  it('labels moves in Polish with the trade split', () => {
    expect(moveLabel(legal[0])).toBe('Zbuduj za 2 💰 (2 dla prawego)');
    expect(moveLabel(legal[2])).toBe('Zbuduj za darmo (łańcuch)');
    expect(moveLabel(legal[3])).toBe('Etap cudu (bez opłat)');
    expect(moveLabel(legal[5])).toBe('Odrzuć za 3 💰');
  });
});
