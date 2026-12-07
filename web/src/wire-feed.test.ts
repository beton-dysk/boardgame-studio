import { describe, expect, it } from 'vitest';
import type { Spot, WireEquipment, WireLogEvent, WireView } from './types';
import type { TextCtx } from './wire';
import { feedItems, feedMemory, feedText, holdMs, MIN_SHOW_MS, SHOW_MS } from './wire-feed';

const at = (stand: number, slot: number): Spot => ({ stand, slot });

const FUSE: WireEquipment = { id: 'fuse', description: '', uses: 1, uses_left: 1, effect: { type: 'absorb_failure' } };
const PARITY: WireEquipment = { id: 'par', description: '', uses: 1, uses_left: 1, effect: { type: 'reveal_parity', modulus: 2 } };

const names = ['Ola', 'Bot 2', 'Bot 3'];
const ctx: TextCtx = {
  me: 0,
  owners: [0, 1, 2, 0],
  name: (s) => names[s],
  isBot: (s) => s > 0,
  equipment: [FUSE, PARITY],
};

const ev = (e: object, n = 0): WireLogEvent => ({ n, ...e }) as WireLogEvent;

function view(log: WireLogEvent[], over: Partial<WireView> = {}): WireView {
  return {
    player: 0,
    mission: 'example-basic',
    turn: 0,
    active: 1,
    failures: 0,
    failure_limit: 3,
    outcome: null,
    log,
    log_len: log.reduce((m, e) => Math.max(m, e.n + 1), 0),
    ...over,
  } as unknown as WireView;
}

describe('feed texts', () => {
  it('says who asked what on whose wire, and the result', () => {
    const miss = feedText(
      ev({ type: 'guess', actor: 1, target: at(0, 2), own: null, wire: 'number:8', hit: false, no_token: false }),
      ctx,
    );
    expect(miss).toEqual({ text: 'Bot 2: czy twój 3. kabel (stojak 1/2) to 8? – pudło', tone: 'bad' });
    const hit = feedText(
      ev({ type: 'guess', actor: 0, target: at(1, 0), own: at(0, 0), wire: 'number:4', hit: true, no_token: false }),
      ctx,
    );
    expect(hit).toEqual({ text: 'Ty: czy 1. kabel Bota 2 to 4? – trafione – przecięto 4', tone: 'good' });
  });

  it('never needs the hidden place of an own wire', () => {
    const t = feedText(
      ev({ type: 'double_detector', actor: 2, a: at(1, 0), b: at(1, 1), own: null, wire: 'number:6', hit: false, cut: null, no_token: true }),
      ctx,
    );
    expect(t.text).toBe('Bot 3: wykrywacz: czy 1. kabel Bota 2 lub 2. kabel Bota 2 to 6? – pudło (bez żetonu)');
    expect(t.tone).toBe('bad');
  });

  it('covers claims kept secret, cuts, equipment and the fuse', () => {
    expect(feedText(ev({ type: 'guess', actor: 1, target: at(2, 0), own: null, wire: null, hit: false, no_token: false }), ctx).text).toBe(
      'Bot 2: wskazuje 1. kabel Bota 3 – pudło',
    );
    expect(feedText(ev({ type: 'solo_cut', actor: 0, wire: 'number:3', count: 2 }), ctx).text).toBe('Ty: przecina swoje kable 3 (2)');
    expect(
      feedText(ev({ type: 'parity', actor: 1, equipment: 'par', target: at(0, 0), modulus: 2, residue: 1 }), ctx).text,
    ).toBe('Bot 2: test parzystości – twój 1. kabel (stojak 1/2) jest nieparzysty');
    expect(
      feedText(ev({ type: 'double_guess', actor: 1, target: at(2, 0), own: [null, at(0, 1)], wires: ['number:1', 'number:3'], hit: true, cut: 'number:3', no_token: false }), ctx).text,
    ).toBe('Bot 2: czy 1. kabel Bota 3 to 1 lub 3? – trafione – przecięto 3');
    expect(feedText(ev({ type: 'absorb', equipment: 'fuse' }), ctx)).toEqual({
      text: 'Bezpiecznik uratował drużynę przed porażką!',
      tone: 'save',
    });
  });
});

describe('what is new in a view', () => {
  const guessEv = (n: number) =>
    ev({ type: 'guess', actor: 1, target: at(0, 2), own: null, wire: 'number:8', hit: false, no_token: false }, n);

  it('announces nothing on the first view, for another game or a shorter log', () => {
    const v = view([guessEv(0), guessEv(1)]);
    expect(feedItems(null, v, ctx, 'AAAA').items).toEqual([]);
    expect(feedItems(feedMemory(v, 'AAAA'), v, ctx, 'BBBB').items).toEqual([]);
    expect(feedItems(feedMemory(v, 'AAAA'), view([]), ctx, 'AAAA').items).toEqual([]);
  });

  it('announces each new log entry once, in order', () => {
    const before = view([guessEv(0)]);
    const after = view([guessEv(0), guessEv(1), ev({ type: 'peek', actor: 2, equipment: 'x', target: at(0, 0) }, 2)]);
    const r = feedItems(feedMemory(before, 'A'), after, ctx, 'A');
    expect(r.items.map((i) => i.id)).toEqual(['1', '2']);
    // Drawing the same state again (the table is redrawn on every click) adds nothing.
    expect(feedItems(r.memory, after, ctx, 'A').items).toEqual([]);
  });

  it('adds the failure counter, a fuse save without it, and the end of the mission', () => {
    const base = view([guessEv(0)], { failures: 1 });
    const missed = view([guessEv(0), guessEv(1)], { failures: 2 });
    const r = feedItems(feedMemory(base, 'A'), missed, ctx, 'A');
    expect(r.items.map((i) => i.text)).toEqual([
      'Bot 2: czy twój 3. kabel (stojak 1/2) to 8? – pudło',
      'Porażki: 2/3',
    ]);

    const saved = view([guessEv(0), guessEv(1), ev({ type: 'absorb', equipment: 'fuse' }, 2)], { failures: 1 });
    const s = feedItems(feedMemory(base, 'A'), saved, ctx, 'A');
    expect(s.items.map((i) => i.tone)).toEqual(['bad', 'save']);
    expect(s.items.some((i) => i.text.startsWith('Porażki'))).toBe(false);

    const lost = view([guessEv(0), guessEv(1), guessEv(2)], { failures: 3, outcome: { result: 'lost', cause: 'failure_limit' } });
    const l = feedItems(feedMemory(missed, 'A'), lost, ctx, 'A');
    expect(l.items.map((i) => i.id)).toEqual(['2', 'fail-3', 'end']);
    expect(l.items[2]).toMatchObject({ tone: 'bad', text: 'Przegraliście Licznik porażek osiągnął limit.' });
    // The end is announced once.
    expect(feedItems(l.memory, lost, ctx, 'A').items).toEqual([]);
  });
});

describe('timing', () => {
  it('shows a box 2.5 s, shorter (never skipped) when many wait', () => {
    expect(holdMs(0)).toBe(SHOW_MS);
    expect(holdMs(2)).toBe(SHOW_MS);
    expect(holdMs(3)).toBeLessThan(SHOW_MS);
    expect(holdMs(50)).toBe(MIN_SHOW_MS);
  });
});
