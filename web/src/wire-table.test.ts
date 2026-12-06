import { describe, expect, it } from 'vitest';
import type { Spot, WireLogEvent, WireSlot, WireView } from './types';
import { buildStands, logText, orientOf, seatPlaces, tableZones, type TextCtx } from './wire';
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
import { wireSvg } from './wire-svg';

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

describe('the table seen from above', () => {
  it('seats the others clockwise from my left', () => {
    expect(seatPlaces(2, 0)).toEqual(['bottom', 'top']);
    expect(seatPlaces(3, 0)).toEqual(['bottom', 'left', 'right']);
    expect(seatPlaces(4, 0)).toEqual(['bottom', 'left', 'top', 'right']);
    expect(seatPlaces(5, 0)).toEqual(['bottom', 'left', 'top', 'top', 'right']);
  });

  it('puts me at the bottom whatever my seat is', () => {
    expect(seatPlaces(4, 2)).toEqual(['top', 'right', 'bottom', 'left']);
    expect(seatPlaces(2, 1)).toEqual(['top', 'bottom']);
  });

  it("turns every seat's wires to face the centre", () => {
    expect(orientOf('bottom')).toBe('up');
    expect(orientOf('top')).toBe('down');
    expect(orientOf('left')).toBe('right');
    expect(orientOf('right')).toBe('left');
  });

  it('groups the stands by the seat of their owner; both of my stands are in front of me', () => {
    const zones = tableZones(buildStands(view(), (s) => names[s]), 3, 0);
    expect(zones.bottom.map((s) => s.stand)).toEqual([0, 3]);
    expect(zones.left.map((s) => s.stand)).toEqual([1]);
    expect(zones.right.map((s) => s.stand)).toEqual([2]);
    expect(zones.top).toEqual([]);
  });

  it('keeps the two stands of one seat together at the top (2 players)', () => {
    const v = view({ owners: [0, 1, 0, 1], announced: [false, false] });
    const zones = tableZones(buildStands(v, (s) => names[s]), 2, 0);
    expect(zones.bottom.map((s) => s.stand)).toEqual([0, 2]);
    expect(zones.top.map((s) => s.stand)).toEqual([1, 3]);
  });

  it('draws a wire turned to a side with its labels upright', () => {
    const up = wireSvg({ key: 'number:7', state: 'hidden', mine: true });
    expect(up).toContain('viewBox="0 0 40 100"');
    expect(up).not.toContain('<g transform');
    const side = wireSvg({ key: 'number:7', state: 'hidden', mine: true }, 'right');
    expect(side).toContain('viewBox="0 0 100 40"');
    expect(side).toContain('translate(100 0) rotate(90)');
    expect(side).toContain('rotate(-90 20 82)');
    const top = wireSvg({ key: 'number:7', state: 'hidden', mine: true }, 'down');
    expect(top).toContain('rotate(180 20 50)');
    expect(top).toContain('>7<');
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
