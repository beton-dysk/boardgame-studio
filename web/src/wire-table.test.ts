import { describe, expect, it } from 'vitest';
import type { Spot, WireLogEvent, WireSlot, WireView } from './types';
import { buildStands, logText, markOf, type TextCtx } from './wire';
import {
  FAILURES_ID,
  diffViews,
  equipmentId,
  helperId,
  poolItemId,
  poolTokenId,
  seatId,
  snapshot,
  standId,
  wireId,
} from './wire-anim';
import { cutPieceSvg, wireSvg } from './wire-svg';

const slot = (state: WireSlot['state'], wire: string | null): WireSlot => ({ state, wire });
const at = (stand: number, slot: number): Spot => ({ stand, slot });
const names = ['Ola', 'Bot 2', 'Bot 3'];

/** Three seats, four stands: seat 0 (me) holds stands 0 and 3. */
function view(over: Partial<WireView> = {}): WireView {
  return {
    player: 0,
    mission: 'example-basic',
    turn: 3,
    active: 0,
    failures: 1,
    failure_limit: 3,
    outcome: null,
    toggles: { solo_cut: true, public_claims: true },
    rules: { hidden_tokens: false, sequence: [], turn_limit: null, communication: false, setup_marks: true, helpers: true },
    wires: [],
    equipment: [{ id: 'spy', description: '', uses: 2, uses_left: 2, effect: { type: 'peek' } }],
    helpers: [
      { seat: 0, id: 'h0', name: 'Saper', description: 'x', effect: { type: 'double_detector' }, uses: 1, uses_left: 1, used: false },
    ],
    announced: [false, false, false],
    marking: false,
    marked: [true, true, true],
    tokens_left: { 'number:1': 2, 'number:3': 0, 'number:2': 1 },
    owners: [0, 1, 2, 0],
    stands: [
      [slot('hidden', 'number:2'), slot('cut', 'number:5'), slot('hidden', 'number:9')],
      [slot('hidden', null), slot('marked', 'number:6'), slot('cut', 'number:11')],
      [slot('hidden', 'number:4'), slot('hidden', null), slot('cut', 'number:8')],
      [slot('hidden', 'number:3')],
    ],
    log: [],
    log_len: 0,
    ...over,
  };
}

describe('mark slots', () => {
  it('keeps the token of a wire in its slot after the wire is cut', () => {
    const v = view({
      stands: [
        [
          { state: 'cut', wire: 'number:5', mark: { wire: 'number:5', exact: true } },
          { state: 'hidden', wire: 'number:9', mark: null },
        ],
        [{ state: 'marked', wire: 'number:6', mark: { wire: 'number:6', exact: true } }],
        [],
        [],
      ],
    });
    const [mine, other] = buildStands(v, (s) => names[s]);
    expect(mine.slots[0].state).toBe('cut');
    expect(mine.slots[0].mark).toEqual({ key: 'number:5', value: 5, fuzzy: false, differs: false });
    expect(mine.slots[1].mark).toBeNull();
    expect(other.slots[0].mark?.value).toBe(6);
  });

  it('shows what the token says even when it differs from my own wire', () => {
    const v = view({
      rules: { ...view().rules, mark_value: 'adjacent' },
      stands: [
        [{ state: 'marked', wire: 'number:2', mark: { wire: 'number:3', exact: false } }],
        [{ state: 'marked', wire: null, mark: { wire: 'number:3', exact: false } }],
        [],
        [],
      ],
    });
    const [mine, other] = buildStands(v, (s) => names[s]);
    expect(mine.slots[0].mark).toEqual({ key: 'number:3', value: 3, fuzzy: true, differs: true });
    // Others see the same token but never the wire.
    expect(other.slots[0].wire).toBeNull();
    expect(other.slots[0].mark).toEqual({ key: 'number:3', value: 3, fuzzy: true, differs: false });
  });

  it('falls back to the wire of a marked slot for a server without marks', () => {
    expect(markOf({ state: 'marked', wire: 'number:7' }, false)?.value).toBe(7);
    expect(markOf({ state: 'hidden', wire: 'number:7' }, true)).toBeNull();
    expect(markOf({ state: 'marked', wire: 'hazard:6.5', mark: { wire: 'hazard:6.5', exact: true } }, false)?.value).toBeNull();
  });
});

describe('wires', () => {
  it('draws the token in the mark slot and not on the wire', () => {
    const onWire = wireSvg({ key: 'number:7', state: 'marked', mine: true });
    const inSlot = wireSvg({ key: 'number:7', state: 'marked', mine: true, inSlot: true });
    expect(onWire).toContain('#f2b84b');
    expect(inSlot).not.toContain('#f2b84b');
  });

  it('draws a wire turned to a side with its labels upright', () => {
    const up = wireSvg({ key: 'number:7', state: 'hidden', mine: true });
    expect(up).toContain('viewBox="0 0 40 80"');
    expect(up).not.toContain('<g transform');
    const side = wireSvg({ key: 'number:7', state: 'hidden', mine: true }, 'right');
    expect(side).toContain('viewBox="0 0 80 40"');
    expect(side).toContain('translate(80 0) rotate(90)');
    expect(side).toContain('rotate(-90 20 64)');
    const top = wireSvg({ key: 'number:7', state: 'hidden', mine: true }, 'down');
    expect(top).toContain('rotate(180 20 40)');
    expect(top).toContain('>7<');
  });

  it('leaves only a stub and an empty outline in the tray where a wire was cut', () => {
    const stub = wireSvg({ key: 'number:7', state: 'cut', stub: true });
    expect(stub).not.toContain('>7<');
    expect(stub).toContain('stroke-dasharray');
    expect(stub.match(/<ellipse/g)).toHaveLength(1);
    // An uncut wire has no stub even when asked for one.
    expect(wireSvg({ key: 'number:7', state: 'hidden', mine: true, stub: true })).toContain('>7<');
  });

  it('draws the cut wire lying in front of the tray with its value large', () => {
    const piece = cutPieceSvg('number:7');
    expect(piece).toContain('>7<');
    expect(piece.match(/<ellipse/g)).toHaveLength(2);
    expect(piece).toContain('w-cut-svg');
    expect(cutPieceSvg('hazard:6.5')).toContain('url(#wc-haz)');
    expect(cutPieceSvg('neutral:6.25')).toContain('url(#wc-neu)');
  });
});

describe('the log says when a failed guess placed no token', () => {
  const ctx: TextCtx = { me: 0, owners: [0, 1, 2, 0], name: (s) => names[s], isBot: (s) => s > 0, equipment: [] };
  const miss = (no_token: boolean): WireLogEvent => ({
    n: 0,
    type: 'guess',
    actor: 1,
    target: at(0, 1),
    own: at(1, 0),
    wire: 'number:3',
    hit: false,
    no_token,
  });

  it('adds the reason only when the pool of that value was empty', () => {
    expect(logText(miss(true), ctx)).toContain('nie położono żetonu: pula żetonów wartości tego kabla jest pusta');
    expect(logText(miss(false), ctx)).not.toContain('żeton');
  });
});

describe('animations: what changed between two views', () => {
  const before = view();

  it('draws nothing for the first view or for a new game', () => {
    expect(diffViews(null, before)).toEqual([]);
    expect(diffViews(snapshot(view({ log_len: 5 })), view({ log_len: 0 }))).toEqual([]);
  });

  it('plays nothing when nothing changed', () => {
    expect(diffViews(snapshot(before), before)).toEqual([]);
  });

  it('starts without animations in another room, even with a similar log', () => {
    const a = view({ log_len: 3 });
    const b = view({ log_len: 3, failures: 2 });
    expect(diffViews(snapshot(a, 'ROOM1'), b, 'ROOM1')).toContainEqual({ kind: 'fail', id: FAILURES_ID });
    expect(diffViews(snapshot(a, 'ROOM1'), b, 'ROOM2')).toEqual([]);
  });

  it('has a stable element id for every part of the table', () => {
    expect(wireId(1, 4)).toBe('w-1-4');
    expect(standId(2)).toBe('stand-2');
    expect(seatId(0)).toBe('seat-0');
    expect(poolTokenId('number:5', 1)).toBe('tok-number-5-1');
    expect(poolItemId('number:5')).toBe('pool-number-5');
    expect(helperId(2)).toBe('helper-2');
    expect(equipmentId('example-spyglass')).toBe('eq-example-spyglass');
  });

  it('finds a cut wire, a new token, the wires pointed at and the failure of a miss', () => {
    const ev: WireLogEvent = { n: 0, type: 'guess', actor: 1, target: at(0, 2), own: at(1, 0), wire: 'number:7', hit: false, no_token: false };
    const after = view({
      log: [ev],
      log_len: 1,
      failures: 2,
      tokens_left: { 'number:1': 2, 'number:3': 0, 'number:2': 0 },
      stands: [
        [slot('hidden', 'number:2'), slot('cut', 'number:5'), slot('marked', 'number:9')],
        [slot('cut', null), slot('marked', 'number:6'), slot('cut', 'number:11')],
        [slot('hidden', 'number:4'), slot('hidden', null), slot('cut', 'number:8')],
        [slot('hidden', 'number:3')],
      ],
    });
    const out = diffViews(snapshot(before), after);
    expect(out).toContainEqual({ kind: 'cut', id: 'w-1-0' });
    expect(out).toContainEqual({ kind: 'mark', id: 'w-0-2' });
    expect(out).toContainEqual({ kind: 'point', id: 'w-0-2' });
    expect(out).toContainEqual({ kind: 'own', id: 'w-1-0' });
    expect(out).toContainEqual({ kind: 'token', id: poolTokenId('number:2', 0) });
    expect(out).toContainEqual({ kind: 'fail', id: FAILURES_ID });
  });

  it("finds a helper and an equipment card that were used and the detector's two wires", () => {
    const ev: WireLogEvent = {
      n: 0,
      type: 'double_detector',
      actor: 0,
      a: at(1, 0),
      b: at(1, 1),
      own: at(0, 0),
      wire: null,
      hit: true,
      cut: at(1, 0),
      no_token: false,
    };
    const after = view({
      log: [ev],
      log_len: 1,
      helpers: [{ ...before.helpers[0], used: true, uses_left: 0 }],
      equipment: [{ ...before.equipment[0], uses_left: 1 }],
    });
    const out = diffViews(snapshot(before), after);
    expect(out).toContainEqual({ kind: 'card', id: 'helper-0' });
    expect(out).toContainEqual({ kind: 'card', id: 'eq-spy' });
    expect(out.filter((e) => e.kind === 'point').map((e) => e.id)).toEqual(['w-1-0', 'w-1-1']);
  });
});

describe('animations of the track and the cards', () => {
  const track = (cut1: number, cut2: number) => ({
    numbers: [
      { value: 1, total: 4, cut: cut1 },
      { value: 2, total: 4, cut: cut2 },
    ],
    specials: [],
  });

  it('places a green token when a value gets two cuts and again when all are cut', () => {
    const before = view({ track: track(0, 0) });
    const two = diffViews(snapshot(before), view({ track: track(2, 0) }));
    expect(two).toContainEqual({ kind: 'place', id: 'trk-tok-number-1' });
    const all = diffViews(snapshot(view({ track: track(2, 0) })), view({ track: track(4, 0) }));
    expect(all).toContainEqual({ kind: 'place', id: 'trk-tok-number-1' });
    // Nothing is placed for a value that did not change.
    expect(diffViews(snapshot(view({ track: track(2, 0) })), view({ track: track(2, 1) })).filter((e) => e.kind === 'place')).toEqual([]);
  });

  it('flips a helper card that was used and unlocks an equipment card', () => {
    const before = view({
      equipment: [{ id: 'spy', description: '', uses: 2, uses_left: 2, effect: { type: 'peek' }, unlocked: false, unlock: { cut: { value: 1, count: 2 } }, progress: { have: 1, need: 2 } }],
    });
    const after = view({
      helpers: [{ ...before.helpers[0], used: true, uses_left: 0 }],
      equipment: [{ ...before.equipment[0], unlocked: true, progress: { have: 2, need: 2 } }],
    });
    const out = diffViews(snapshot(before), after);
    expect(out).toContainEqual({ kind: 'flip', id: 'helper-0' });
    expect(out).toContainEqual({ kind: 'unlock', id: 'eq-spy' });
  });
});
