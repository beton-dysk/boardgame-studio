import { describe, expect, it } from 'vitest';
import { cardBlocks, missionName, roomGame, sortMissions, tabOf } from './games';
import type { MissionInfo, Spot, WireEquipment, WireLogEvent, WireMove, WireSlot, WireView } from './types';
import {
  buildStands,
  detectorReady,
  dimmedOwn,
  equipmentPlan,
  helperUsable,
  initialUi,
  isMarking,
  logText,
  nextStep,
  outcomeText,
  parseWire,
  pickable,
  readyMove,
  ruleNotes,
  setMode,
  soloCutWires,
  soloSpots,
  stepHint,
  tapSpot,
  tokenPool,
  turnText,
  usableEquipment,
  wireText,
  type TextCtx,
} from './wire';
import { valueColor, wireLook, wireSvg } from './wire-svg';

const slot = (state: WireSlot['state'], wire: string | null): WireSlot => ({ state, wire });
const at = (stand: number, slot: number): Spot => ({ stand, slot });

const SPY: WireEquipment = { id: 'spy', description: 'Example card', uses: 2, uses_left: 2, effect: { type: 'peek' } };
const COMPARE: WireEquipment = { id: 'cmp', description: '', uses: 1, uses_left: 1, effect: { type: 'compare', or_equal: false } };
const TWIN: WireEquipment = { id: 'twin', description: '', uses: 1, uses_left: 1, effect: { type: 'double_guess' } };
const FUSE: WireEquipment = { id: 'fuse', description: '', uses: 1, uses_left: 1, effect: { type: 'absorb_failure' } };
const EQ = [SPY, COMPARE, TWIN, FUSE];

/**
 * Three seats, four stands: seat 0 (me) holds stands 0 and 3, seat 1 stand 1,
 * seat 2 stand 2 (where I peeked at slot 0).
 */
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
    equipment: EQ,
    helpers: [
      { seat: 0, id: 'h0', name: 'Saper', description: 'x', effect: { type: 'double_detector' }, uses: 1, uses_left: 1, used: false },
    ],
    announced: [false, true, false],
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

const names = ['Ola', 'Bot 2', 'Bot 3'];
const text: TextCtx = {
  me: 0,
  owners: [0, 1, 2, 0],
  name: (s) => names[s],
  isBot: (s) => s > 0,
  equipment: EQ,
};

const guess = (target: Spot, own: Spot): WireMove => ({ kind: 'guess', target, own });
const OWN = [at(0, 0), at(0, 2), at(3, 0)];

const LEGAL: WireMove[] = [
  ...[at(1, 0), at(1, 1), at(2, 0), at(2, 1)].flatMap((t) => OWN.map((o) => guess(t, o))),
  { kind: 'solo_cut', wire: 'number:9' },
  { kind: 'solo_cut', wire: 'number:2' },
  { kind: 'peek', equipment: 'spy', target: at(1, 0) },
  { kind: 'peek', equipment: 'spy', target: at(2, 1) },
  { kind: 'compare', equipment: 'cmp', a: at(1, 0), b: at(2, 1) },
  { kind: 'compare', equipment: 'cmp', a: at(0, 0), b: at(1, 0) },
  { kind: 'double_guess', equipment: 'twin', target: at(1, 0), own: at(0, 0), other: at(0, 2) },
  { kind: 'double_guess', equipment: 'twin', target: at(1, 0), own: at(0, 0), other: at(3, 0) },
  { kind: 'double_detector', a: at(1, 0), b: at(1, 1), own: at(0, 0) },
  { kind: 'double_detector', a: at(1, 0), b: at(1, 1), own: at(3, 0) },
  { kind: 'double_detector', a: at(2, 0), b: at(2, 1), own: at(0, 2) },
];

describe('wires', () => {
  it('parses keys into tile labels', () => {
    expect(parseWire('number:7')).toMatchObject({ kind: 'number', pos: 7, value: 7, label: '7', sub: '' });
    expect(parseWire('hazard:6.5')).toMatchObject({ kind: 'hazard', pos: 6.5, value: null, label: '!', sub: '6.5' });
    expect(parseWire('neutral:6.25')).toMatchObject({ kind: 'neutral', pos: 6.25, label: '○' });
  });

  it('names wires for texts', () => {
    expect(wireText('number:12')).toBe('12');
    expect(wireText('hazard:6.5')).toBe('niebezpieczny 6.5');
    expect(wireText('neutral:6.25')).toBe('neutralny 6.25');
  });
});

describe('stands', () => {
  const stands = buildStands(view(), (s) => names[s]);

  it('draws one tray per stand and labels the two stands I hold', () => {
    expect(stands.map((s) => s.title)).toEqual(['Twój stojak 1/2', 'Bot 2', 'Bot 3', 'Twój stojak 2/2']);
    expect(stands.map((s) => s.mine)).toEqual([true, false, false, true]);
    expect(stands[3].slots).toHaveLength(1);
  });

  it('names another seat that holds two stands', () => {
    const v = view({ owners: [0, 1, 2, 1] });
    expect(buildStands(v, (s) => names[s]).map((s) => s.title)).toEqual(['Twój stojak', 'Bot 2 · stojak 1/2', 'Bot 3', 'Bot 2 · stojak 2/2']);
  });

  it('shows my wires and keeps tokens and cut wires in place', () => {
    expect(stands[0].slots.map((s) => s.wire?.label)).toEqual(['2', '5', '9']);
    expect(stands[0].slots.every((s) => !s.peeked)).toBe(true);
    expect(stands[1].slots.map((s) => s.state)).toEqual(['hidden', 'marked', 'cut']);
    expect(stands[1].slots[0].wire).toBeNull();
    expect(stands.map((s) => s.uncut)).toEqual([2, 2, 2, 1]);
  });

  it('marks a peeked wire of another seat', () => {
    expect(stands[2].slots[0].peeked).toBe(true);
    expect(stands[2].slots[0].wire?.label).toBe('4');
  });

  it('flags the active seat on all of its stands', () => {
    expect(stands.map((s) => s.active)).toEqual([true, false, false, true]);
    expect(stands.map((s) => s.announced)).toEqual([false, true, false, false]);
  });

  it('lists the token pool by value', () => {
    expect(tokenPool(view()).map((p) => [p.value, p.left, p.total])).toEqual([
      [1, 2, 2],
      [2, 1, 2],
      [3, 0, 2],
    ]);
  });
});

describe('legal move helpers', () => {
  it('lists solo cuts sorted', () => {
    expect(soloCutWires(LEGAL)).toEqual(['number:2', 'number:9']);
  });

  it('knows which equipment can be used now', () => {
    expect([...usableEquipment(LEGAL)].sort()).toEqual(['cmp', 'spy', 'twin']);
    expect(usableEquipment([{ kind: 'solo_cut', wire: 'number:1' }]).size).toBe(0);
  });

  it('offers the double detector only when it is legal', () => {
    expect(detectorReady(LEGAL)).toBe(true);
    expect(detectorReady(LEGAL.filter((m) => m.kind !== 'double_detector'))).toBe(false);
  });

  it('lets me use my own unused helper only on my turn while the detector is legal', () => {
    const v = view();
    const mine = v.helpers[0];
    expect(helperUsable(mine, v, LEGAL)).toBe(true);
    expect(helperUsable({ ...mine, used: true }, v, LEGAL)).toBe(false);
    expect(helperUsable({ ...mine, seat: 1 }, v, LEGAL)).toBe(false);
    expect(helperUsable(mine, view({ active: 1 }), LEGAL)).toBe(false);
    expect(helperUsable(mine, v, LEGAL.filter((m) => m.kind !== 'double_detector'))).toBe(false);
    expect(helperUsable(mine, view({ outcome: { result: 'won' } as WireView['outcome'] }), LEGAL)).toBe(false);
    expect(helperUsable(undefined, v, LEGAL)).toBe(false);
  });

  it('aims each kind of card', () => {
    expect(equipmentPlan({ type: 'peek' })).toBe('target');
    expect(equipmentPlan({ type: 'reveal_parity', modulus: 2 })).toBe('target');
    expect(equipmentPlan({ type: 'compare' })).toBe('pair');
    expect(equipmentPlan({ type: 'swap_wires' })).toBe('pair');
    expect(equipmentPlan({ type: 'double_guess' })).toBe('double');
    expect(equipmentPlan({ type: 'absorb_failure' })).toBe('passive');
  });
});

const keys = (set: Set<string>): string[] => [...set].sort();

describe('guess: a target wire, then my own wire', () => {
  it('offers targets on other stands and my own wires as the named wire', () => {
    const ok = pickable(LEGAL, initialUi());
    expect(keys(ok.targets)).toEqual(['1:0', '1:1', '2:0', '2:1']);
    expect(keys(ok.owns)).toEqual(['0:0', '0:2', '3:0']);
    expect(nextStep(initialUi(), LEGAL)).toBe('target');
  });

  it('builds the move from a target and an own wire, in either order', () => {
    let ui = tapSpot(initialUi(), LEGAL, at(1, 0));
    expect(ui.picks).toEqual([at(1, 0)]);
    expect(nextStep(ui, LEGAL)).toBe('own');
    expect(readyMove(ui, LEGAL)).toBeNull();
    ui = tapSpot(ui, LEGAL, at(3, 0));
    expect(nextStep(ui, LEGAL)).toBe('confirm');
    expect(readyMove(ui, LEGAL)).toEqual({ kind: 'guess', target: at(1, 0), own: at(3, 0) });

    const own = tapSpot(initialUi(), LEGAL, at(0, 2));
    expect(own.owns).toEqual([at(0, 2)]);
    expect(readyMove(tapSpot(own, LEGAL, at(2, 1)), LEGAL)).toEqual({ kind: 'guess', target: at(2, 1), own: at(0, 2) });
  });

  it('ignores taps that no legal move allows', () => {
    const ui = initialUi();
    expect(tapSpot(ui, LEGAL, at(1, 2))).toBe(ui); // a cut wire
    expect(tapSpot(ui, LEGAL, at(0, 1))).toBe(ui); // my cut wire
  });

  it('unpicks a wire tapped twice and replaces a pick with another target', () => {
    let ui = tapSpot(tapSpot(initialUi(), LEGAL, at(1, 0)), LEGAL, at(0, 0));
    expect(tapSpot(ui, LEGAL, at(1, 0)).picks).toEqual([]);
    expect(tapSpot(ui, LEGAL, at(0, 0)).owns).toEqual([]);
    ui = tapSpot(ui, LEGAL, at(2, 1));
    expect(ui.picks).toEqual([at(2, 1)]);
    expect(ui.owns).toEqual([at(0, 0)]);
    ui = tapSpot(ui, LEGAL, at(3, 0));
    expect(ui.owns).toEqual([at(3, 0)]);
  });

  it('drops an own wire that no longer fits a new target', () => {
    // Only stand 2 can be pointed at with my 2nd wire on stand 0.
    const legal: WireMove[] = [guess(at(1, 0), at(0, 0)), guess(at(2, 0), at(0, 0)), guess(at(2, 0), at(0, 2))];
    let ui = tapSpot(tapSpot(initialUi(), legal, at(2, 0)), legal, at(0, 2));
    expect(readyMove(ui, legal)).toEqual(guess(at(2, 0), at(0, 2)));
    ui = tapSpot(ui, legal, at(1, 0));
    expect(ui.picks).toEqual([at(1, 0)]);
    expect(ui.owns).toEqual([]);
  });

  it('dims my own wires that cannot be named', () => {
    const legal = LEGAL.filter((m) => !(m.kind === 'guess' && m.own.stand === 0 && m.own.slot === 2));
    expect(keys(dimmedOwn(view(), initialUi(), legal))).toEqual(['0:2']);
    expect(dimmedOwn(view({ active: 1 }), initialUi(), legal).size).toBe(0);
    // Once a target is picked, wires that cannot answer it are dimmed too.
    const narrow: WireMove[] = [guess(at(1, 0), at(0, 0)), guess(at(2, 0), at(3, 0))];
    const ui = tapSpot(initialUi(), narrow, at(1, 0));
    expect(keys(dimmedOwn(view(), ui, narrow))).toEqual(['0:2', '3:0']);
  });
});

describe('solo cut: a mode with a confirmation', () => {
  const solo = (wire: string) => setMode(initialUi(), { type: 'solo', wire });

  it('is ready to confirm at once, with the legal solo cut of that value', () => {
    expect(readyMove(solo('number:9'), LEGAL)).toEqual({ kind: 'solo_cut', wire: 'number:9' });
    expect(nextStep(solo('number:9'), LEGAL)).toBe('confirm');
  });

  it('is not ready for a value that cannot be cut alone', () => {
    expect(readyMove(solo('number:5'), LEGAL)).toBeNull();
  });

  it('makes no wire tappable while it waits', () => {
    const ok = pickable(LEGAL, solo('number:9'));
    expect(ok.targets.size + ok.owns.size).toBe(0);
    expect(tapSpot(solo('number:9'), LEGAL, at(1, 0)).mode).toEqual({ type: 'solo', wire: 'number:9' });
  });

  it('toggles off when the same value is chosen again and switches to another value', () => {
    expect(setMode(solo('number:9'), { type: 'solo', wire: 'number:9' }).mode).toEqual({ type: 'guess' });
    expect(setMode(solo('number:9'), { type: 'solo', wire: 'number:2' }).mode).toEqual({ type: 'solo', wire: 'number:2' });
  });

  it('finds my uncut wires of the value, for the highlight', () => {
    expect(soloSpots(view(), 'number:9')).toEqual([at(0, 2)]);
    expect(soloSpots(view(), 'number:5')).toEqual([]);
    expect(soloSpots(view(), 'number:6')).toEqual([]);
  });

  it('says what the cut does in the small hint', () => {
    expect(stepHint(solo('number:9'), LEGAL, EQ)).toContain('Przetniesz wszystkie swoje kable');
  });
});

describe('setup marks', () => {
  const marks: WireMove[] = [{ kind: 'mark', own: at(0, 0) }, { kind: 'mark', own: at(3, 0) }];

  it('marks one own wire and nothing else', () => {
    expect(isMarking(marks)).toBe(true);
    expect(isMarking(LEGAL)).toBe(false);
    expect(keys(pickable(marks, initialUi()).owns)).toEqual(['0:0', '3:0']);
    expect(pickable(marks, initialUi()).targets.size).toBe(0);
    expect(nextStep(initialUi(), marks)).toBe('own');
    const ui = tapSpot(initialUi(), marks, at(3, 0));
    expect(readyMove(ui, marks)).toEqual({ kind: 'mark', own: at(3, 0) });
    expect(stepHint(initialUi(), marks, EQ)).toContain('Oznacz jeden swój kabel');
  });

  it('dims own wires whose value has no token left', () => {
    expect(keys(dimmedOwn(view({ marking: true }), initialUi(), marks))).toEqual(['0:2']);
  });
});

describe('double detector: two targets on one stand and an own wire', () => {
  it('needs two wires on a stand, then my own wire', () => {
    let ui = setMode(initialUi(), { type: 'detector' });
    expect(keys(pickable(LEGAL, ui).targets)).toEqual(['1:0', '1:1', '2:0', '2:1']);
    ui = tapSpot(ui, LEGAL, at(1, 0));
    // Only the other wire on the same stand pairs with it.
    expect(keys(pickable(LEGAL, ui).targets)).toEqual(['1:0', '1:1']);
    expect(readyMove(ui, LEGAL)).toBeNull();
    ui = tapSpot(ui, LEGAL, at(1, 1));
    expect(nextStep(ui, LEGAL)).toBe('own');
    ui = tapSpot(ui, LEGAL, at(3, 0));
    expect(readyMove(ui, LEGAL)).toEqual({ kind: 'double_detector', a: at(1, 0), b: at(1, 1), own: at(3, 0) });
  });

  it('takes the two targets in either order', () => {
    let ui = setMode(initialUi(), { type: 'detector' });
    ui = tapSpot(tapSpot(tapSpot(ui, LEGAL, at(1, 1)), LEGAL, at(1, 0)), LEGAL, at(0, 0));
    expect(readyMove(ui, LEGAL)).toMatchObject({ kind: 'double_detector', own: at(0, 0) });
  });
});

describe('double detector: select, deselect, block, cancel', () => {
  const detector = (): ReturnType<typeof initialUi> => setMode(initialUi(), { type: 'detector' });

  it('toggles a picked target by tapping it again', () => {
    let ui = tapSpot(detector(), LEGAL, at(1, 0));
    expect(ui.picks).toEqual([at(1, 0)]);
    ui = tapSpot(ui, LEGAL, at(1, 0));
    expect(ui.picks).toEqual([]);
    ui = tapSpot(tapSpot(ui, LEGAL, at(1, 0)), LEGAL, at(1, 1));
    expect(ui.picks).toEqual([at(1, 0), at(1, 1)]);
    ui = tapSpot(ui, LEGAL, at(1, 1));
    expect(ui.picks).toEqual([at(1, 0)]);
  });

  it('does not reset two picked wires when a third one is tapped', () => {
    const two = tapSpot(tapSpot(detector(), LEGAL, at(1, 0)), LEGAL, at(1, 1));
    expect(two.picks).toEqual([at(1, 0), at(1, 1)]);
    // A wire on another stand that is legal on its own, one that is not legal at all, an own wire's stand.
    expect(tapSpot(two, LEGAL, at(2, 0))).toBe(two);
    expect(tapSpot(two, LEGAL, at(2, 1))).toBe(two);
    expect(tapSpot(two, LEGAL, at(1, 2))).toBe(two);
    // Only the picked wires stay tappable among the targets.
    expect(keys(pickable(LEGAL, two).targets)).toEqual(['1:0', '1:1']);
    // The own wire can still be chosen and changed.
    const full = tapSpot(two, LEGAL, at(0, 0));
    expect(readyMove(full, LEGAL)).toMatchObject({ kind: 'double_detector', own: at(0, 0) });
    expect(tapSpot(full, LEGAL, at(3, 0)).owns).toEqual([at(3, 0)]);
    expect(tapSpot(full, LEGAL, at(3, 0)).picks).toEqual([at(1, 0), at(1, 1)]);
  });

  it('cancel (leaving the mode) clears the picks', () => {
    const full = tapSpot(tapSpot(tapSpot(detector(), LEGAL, at(1, 0)), LEGAL, at(1, 1)), LEGAL, at(0, 0));
    expect(setMode(full, { type: 'detector' })).toEqual(initialUi());
    expect(initialUi().picks).toEqual([]);
  });
});

describe('equipment interaction', () => {
  it('toggles a mode and drops the picks', () => {
    const on = setMode(tapSpot(initialUi(), LEGAL, at(1, 0)), { type: 'equip', id: 'spy' });
    expect(on).toEqual({ mode: { type: 'equip', id: 'spy' }, picks: [], owns: [] });
    expect(setMode(on, { type: 'equip', id: 'spy' }).mode).toEqual({ type: 'guess' });
    expect(setMode(on, { type: 'equip', id: 'cmp' }).mode).toEqual({ type: 'equip', id: 'cmp' });
    expect(setMode(on, { type: 'announce' }).mode).toEqual({ type: 'announce' });
    expect(setMode(setMode(initialUi(), { type: 'detector' }), { type: 'detector' }).mode).toEqual({ type: 'guess' });
  });

  it('aims a single-target card at its own legal wires', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'spy' });
    expect(keys(pickable(LEGAL, ui).targets)).toEqual(['1:0', '2:1']);
    ui = tapSpot(ui, LEGAL, at(2, 1));
    expect(readyMove(ui, LEGAL)).toEqual({ kind: 'peek', equipment: 'spy', target: at(2, 1) });
  });

  it('needs two wires for a pair card, and only offers partners for the second', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'cmp' });
    expect(keys(pickable(LEGAL, ui).targets)).toEqual(['0:0', '1:0', '2:1']);
    ui = tapSpot(ui, LEGAL, at(0, 0));
    expect(keys(pickable(LEGAL, ui).targets)).toEqual(['0:0', '1:0']);
    expect(readyMove(ui, LEGAL)).toBeNull();
    ui = tapSpot(ui, LEGAL, at(1, 0));
    expect(readyMove(ui, LEGAL)).toEqual({ kind: 'compare', equipment: 'cmp', a: at(0, 0), b: at(1, 0) });
  });

  it('matches a pair picked in the reverse order', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'cmp' });
    ui = tapSpot(tapSpot(ui, LEGAL, at(2, 1)), LEGAL, at(1, 0));
    expect(readyMove(ui, LEGAL)).toMatchObject({ kind: 'compare', a: at(1, 0), b: at(2, 1) });
  });

  it('names two own wires of different values for a double guess', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'twin' });
    ui = tapSpot(ui, LEGAL, at(1, 0));
    expect(nextStep(ui, LEGAL)).toBe('own');
    expect(keys(pickable(LEGAL, ui).owns)).toEqual(['0:0', '0:2', '3:0']);
    ui = tapSpot(ui, LEGAL, at(0, 0));
    expect(readyMove(ui, LEGAL)).toBeNull();
    // Only the wires that pair with the first one remain.
    expect(keys(pickable(LEGAL, ui).owns)).toEqual(['0:0', '0:2', '3:0']);
    ui = tapSpot(ui, LEGAL, at(3, 0));
    expect(readyMove(ui, LEGAL)).toMatchObject({ kind: 'double_guess', equipment: 'twin', own: at(0, 0), other: at(3, 0) });
    // A third tap starts a new pair.
    expect(tapSpot(ui, LEGAL, at(0, 2)).owns).toEqual([at(0, 2)]);
  });

  it('announces one of my own wires', () => {
    const legal: WireMove[] = [{ kind: 'announce', own: at(0, 2) }, { kind: 'announce', own: at(3, 0) }];
    let ui = setMode(initialUi(), { type: 'announce' });
    expect(keys(pickable(legal, ui).owns)).toEqual(['0:2', '3:0']);
    ui = tapSpot(ui, legal, at(0, 2));
    expect(readyMove(ui, legal)).toEqual({ kind: 'announce', own: at(0, 2) });
  });
});

describe('log texts', () => {
  const ev = (e: object): WireLogEvent => ({ n: 1, ...e }) as WireLogEvent;

  it('describes a setup mark', () => {
    expect(logText(ev({ type: 'mark', actor: 1, own: at(1, 2), wire: 'number:7' }), text)).toBe(
      'Bot 2 oznaczył swój 3. kabel: 7',
    );
  });

  it('does not name a place for an own wire that the log hides (a miss seen by another seat)', () => {
    expect(
      logText(ev({ type: 'guess', actor: 1, target: at(0, 2), own: null, wire: 'number:8', hit: false, no_token: false }), text),
    ).toBe('Bot 2 wskazał Twój 3. kabel (stojak 1/2), wybierając jeden ze swoich kabli: 8 – pudło');
    expect(
      logText(
        ev({ type: 'double_guess', actor: 1, target: at(2, 0), own: [null, null], wires: ['number:1', 'number:3'], hit: false, cut: null, no_token: false }),
        text,
      ),
    ).toBe('Bot 2 wskazał podwójnie 1. kabel Bota 3, wybierając dwa swoje kable: 1 lub 3 – pudło');
    expect(
      logText(
        ev({ type: 'double_guess', actor: 1, target: at(2, 0), own: [null, at(1, 0)], wires: ['number:1', 'number:3'], hit: true, cut: 'number:3', no_token: false }),
        text,
      ),
    ).toBe('Bot 2 wskazał podwójnie 1. kabel Bota 3, wybierając swój 1. kabel i drugi swój kabel: 1 lub 3 – trafienie (przecięto 3)');
    expect(
      logText(
        ev({ type: 'double_detector', actor: 1, a: at(0, 0), b: at(0, 1), own: null, wire: 'number:6', hit: false, cut: null, no_token: false }),
        text,
      ),
    ).toBe('Bot 2 użył podwójnego wykrywacza: Twój 1. kabel (stojak 1/2) i Twój 2. kabel (stojak 1/2), wybierając jeden ze swoich kabli: 6 – pudło');
  });

  it('describes a bot guess with the own wire it named', () => {
    expect(
      logText(ev({ type: 'guess', actor: 1, target: at(2, 2), own: at(1, 0), wire: 'number:7', hit: true, no_token: false }), text),
    ).toBe('Bot 2 wskazał 3. kabel Bota 3, wybierając swój 1. kabel: 7 – trafienie');
  });

  it('names a human actor and says "Twój" when the target is mine', () => {
    const t: TextCtx = { ...text, isBot: (s) => s === 2 };
    expect(
      logText(ev({ type: 'guess', actor: 0, target: at(1, 0), own: at(0, 1), wire: 'number:4', hit: false, no_token: false }), t),
    ).toBe('Ola wskazał(a) 1. kabel gracza Bot 2, wybierając swój 2. kabel (stojak 1/2): 4 – pudło');
    expect(
      logText(ev({ type: 'guess', actor: 1, target: at(3, 1), own: at(1, 0), wire: null, hit: false, no_token: true }), text),
    ).toBe('Bot 2 wskazał Twój 2. kabel (stojak 2/2), wybierając swój 1. kabel – pudło (nie położono żetonu: pula żetonów wartości tego kabla jest pusta, kabel zostaje zakryty)');
  });

  it('describes solo cuts, announcements and absorbed failures', () => {
    expect(logText(ev({ type: 'solo_cut', actor: 2, wire: 'number:3', count: 4 }), text)).toBe(
      'Bot 3 przeciął samodzielnie wszystkie kable 3 (4)',
    );
    expect(logText(ev({ type: 'announce', actor: 0, own: at(0, 1), wire: 'number:5' }), text)).toBe(
      'Ola ujawnił(a) swój 2. kabel (stojak 1/2): 5',
    );
    expect(logText(ev({ type: 'absorb', equipment: 'fuse' }), text)).toBe('Karta „Bezpiecznik” pochłonęła porażkę');
  });

  it('describes equipment: parity, compare, peek (no value) and double guess', () => {
    expect(
      logText(ev({ type: 'parity', actor: 1, equipment: 'p', target: at(2, 0), modulus: 2, residue: 1 }), text),
    ).toBe('Bot 2 użył karty „p”: 1. kabel Bota 3 jest nieparzysty');
    expect(
      logText(ev({ type: 'compare', actor: 0, equipment: 'cmp', a: at(1, 0), b: at(2, 1), or_equal: false, holds: true }), text),
    ).toBe('Ola użył(a) karty „Porównanie”: 1. kabel Bota 2 jest mniejszy niż 2. kabel Bota 3? – tak');
    expect(logText(ev({ type: 'peek', actor: 1, equipment: 'spy', target: at(0, 2) }), text)).toBe(
      'Bot 2 zerknął (karta „Zerknięcie”) na Twój 3. kabel (stojak 1/2)',
    );
    expect(
      logText(
        ev({
          type: 'double_guess',
          actor: 1,
          target: at(2, 0),
          own: [at(1, 0), at(1, 1)],
          wires: ['number:1', 'number:2'],
          hit: true,
          cut: 'number:2',
          no_token: false,
        }),
        text,
      ),
    ).toBe('Bot 2 wskazał podwójnie 1. kabel Bota 3, wybierając swój 1. kabel i swój 2. kabel: 1 lub 2 – trafienie (przecięto 2)');
  });

  it('describes the double detector', () => {
    expect(
      logText(
        ev({ type: 'double_detector', actor: 1, a: at(2, 0), b: at(2, 1), own: at(1, 0), wire: 'number:4', hit: true, cut: at(2, 1), no_token: false }),
        text,
      ),
    ).toBe('Bot 2 użył podwójnego wykrywacza: 1. kabel Bota 3 i 2. kabel Bota 3, wybierając swój 1. kabel: 4 – trafienie (przecięto 2. kabel Bota 3)');
    expect(
      logText(
        ev({ type: 'double_detector', actor: 1, a: at(0, 0), b: at(0, 1), own: at(1, 0), wire: null, hit: false, cut: null, no_token: false }),
        text,
      ),
    ).toBe('Bot 2 użył podwójnego wykrywacza: Twój 1. kabel (stojak 1/2) i Twój 2. kabel (stojak 1/2), wybierając swój 1. kabel – pudło');
  });

  it('describes the outcome and whose turn it is', () => {
    expect(outcomeText({ result: 'won' }).title).toBe('Wygraliście!');
    expect(outcomeText({ result: 'lost', cause: 'hazard' }).detail).toBe('Ujawniono niebezpieczny kabel.');
    expect(turnText(view(), text)).toBe('Twoja kolej');
    expect(turnText(view({ active: 1 }), text)).toBe('Kolej: Bot 2');
    expect(turnText(view({ active: 1, marking: true }), text)).toBe('Kolej: Bot 2 (oznacza kabel)');
    expect(turnText(view({ active: null, outcome: { result: 'won' } }), text)).toBe('Wygraliście!');
  });
});

describe('rules notes', () => {
  it('lists the rules in effect', () => {
    const notes = ruleNotes(
      view({
        toggles: { solo_cut: false, public_claims: false },
        rules: {
          hidden_tokens: true,
          sequence: [['number:1', 'number:2'], ['number:3']],
          turn_limit: 24,
          communication: true,
          setup_marks: false,
          helpers: false,
        },
        wires: [
          { key: 'number:1', kind: 'number', value: 1, copies: 4, nameable: true, ends_game_on_cut: false },
          { key: 'number:2', kind: 'number', value: 2, copies: 4, nameable: true, ends_game_on_cut: false },
          { key: 'hazard:1.5', kind: 'hazard', value: null, copies: 1, nameable: false, ends_game_on_cut: true },
        ],
      }),
    );
    const all = notes.join('\n');
    expect(all).toContain('Kable numerowane 1–2, po 4');
    expect(all).toContain('Samodzielne cięcie jest wyłączone.');
    expect(all).toContain('Bez oznaczania kabli na starcie.');
    expect(all).toContain('Bez kart pomocników.');
    expect(all).toContain('Kolejność cięcia: 1–2 → 3.');
    expect(all).toContain('Limit akcji: 24.');
  });
});

describe('missions and games', () => {
  const mission = (id: string, number: number, title: string): MissionInfo => ({
    id,
    number,
    title,
    card: { front: 'Gracze: 2–5.', back: 'CEL\nPrzeciąć wszystko.' },
    description: 'English',
    players: { min: 2, max: 5 },
  });

  it('names a mission by its number and title', () => {
    expect(missionName(mission('m', 3, 'Kable bez numeru'))).toBe('Misja 3: Kable bez numeru');
    expect(missionName({ id: 'old' })).toBe('old');
  });

  it('sorts missions by number', () => {
    const list = [mission('c', 3, 'C'), mission('a', 1, 'A'), mission('b', 2, 'B')];
    expect(sortMissions(list).map((m) => m.id)).toEqual(['a', 'b', 'c']);
    expect(list[0].id).toBe('c');
  });

  it('splits a mission card into headed blocks', () => {
    const back = 'CEL\nPrzeciąć wszystko.\n\nŻETONY\nPo 2 żetony na wartość.\n• Strzał. Wskaż kabel.\n\nBez nagłówka.\nDruga linia.';
    expect(cardBlocks(back)).toEqual([
      { heading: 'CEL', lines: ['Przeciąć wszystko.'] },
      { heading: 'ŻETONY', lines: ['Po 2 żetony na wartość.', '• Strzał. Wskaż kabel.'] },
      { heading: null, lines: ['Bez nagłówka.', 'Druga linia.'] },
    ]);
    expect(cardBlocks('Gracze: 2–5.\nKable: 1–12.')).toEqual([{ heading: null, lines: ['Gracze: 2–5.', 'Kable: 1–12.'] }]);
    expect(cardBlocks('')).toEqual([]);
  });

  it('maps rooms to games', () => {
    expect(roomGame({ game: 'wire-coop' })).toBe('wire-coop');
    expect(roomGame({ ruleset: 'civ-draft' })).toBe('civ-draft');
    expect(roomGame({})).toBe('civ-draft');
    expect(roomGame(null)).toBe('civ-draft');
    expect(tabOf('wire-coop').label).toBe('Kable');
    expect(tabOf('civ-draft').label).toBe('Cywilizacje');
    expect(tabOf('nope').id).toBe('civ-draft');
  });
});

describe('wire drawings', () => {
  it('gives every value 1-12 its own colour', () => {
    const colours = new Set(Array.from({ length: 12 }, (_, i) => valueColor(i + 1)));
    expect(colours.size).toBe(12);
    expect(valueColor(15)).toMatch(/^hsl\(/);
  });

  it('draws a face-down wire from its back, with no number', () => {
    const look = wireLook({ key: null, state: 'hidden' });
    expect(look).toMatchObject({ back: true, cut: false, token: null });
    const svg = wireSvg({ key: null, state: 'hidden' });
    expect(svg).toContain('url(#wc-back)');
    expect(svg).toContain('>?<');
  });

  it('draws my own wire face up with its number on the tag', () => {
    const svg = wireSvg({ key: 'number:7', state: 'hidden', mine: true });
    expect(svg).toContain(valueColor(7));
    expect(svg).toContain('>7<');
    expect(svg).not.toContain('url(#wc-back)');
  });

  it('shows a marked wire of another seat face down with a token', () => {
    const look = wireLook({ key: 'number:6', state: 'marked', mine: false });
    expect(look).toMatchObject({ back: true, token: 6 });
    expect(wireSvg({ key: 'number:6', state: 'marked' })).toContain('>6<');
    expect(wireLook({ key: 'number:6', state: 'marked', mine: true })).toMatchObject({ back: false, token: 6 });
  });

  it('draws a cut wire in two pieces with copper ends', () => {
    const svg = wireSvg({ key: 'number:5', state: 'cut' });
    expect(svg.match(/<ellipse/g)).toHaveLength(2);
    expect(svg).toContain('>5<');
    expect(wireSvg({ key: 'number:5', state: 'hidden', mine: true }).match(/<ellipse/g)).toBeNull();
  });

  it('draws special wires distinctly and marks a peeked wire', () => {
    expect(wireSvg({ key: 'hazard:6.5', state: 'hidden', peeked: true })).toContain('url(#wc-haz)');
    expect(wireSvg({ key: 'neutral:6.25', state: 'cut' })).toContain('url(#wc-neu)');
    expect(wireLook({ key: 'number:4', state: 'hidden', peeked: true }).secret).toBe(true);
    expect(wireLook({ key: 'number:4', state: 'hidden', mine: true }).secret).toBe(false);
  });
});
