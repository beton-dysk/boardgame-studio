import { describe, expect, it } from 'vitest';
import { missionDescription, missionName, roomGame, tabOf } from './games';
import type { WireEquipment, WireLogEvent, WireMove, WireSlot, WireView } from './types';
import {
  buildRows,
  doubleValues,
  equipmentPlan,
  initialUi,
  logText,
  offeredValues,
  outcomeText,
  parseWire,
  pickable,
  readyMove,
  rowOrder,
  ruleNotes,
  setMode,
  slotBounds,
  soloCutWires,
  tapSlot,
  toggleValue,
  turnText,
  usableEquipment,
  valueOptions,
  wireText,
  type TextCtx,
  type WireUi,
} from './wire';

const slot = (state: WireSlot['state'], wire: string | null): WireSlot => ({ state, wire });

const SPY: WireEquipment = {
  id: 'example-spyglass',
  description: 'Example card',
  uses: 2,
  uses_left: 2,
  effect: { type: 'peek' },
};
const COMPARE: WireEquipment = { id: 'cmp', description: '', uses: 1, uses_left: 1, effect: { type: 'compare', or_equal: false } };
const TWIN: WireEquipment = { id: 'twin', description: '', uses: 1, uses_left: 1, effect: { type: 'double_guess' } };
const FUSE: WireEquipment = { id: 'fuse', description: '', uses: 1, uses_left: 1, effect: { type: 'absorb_failure' } };

/** Seat 0 is me and holds 2, 5, 9; seat 1 has a marked 6 and a cut 11; seat 2 is face down. */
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
    rules: { hidden_tokens: false, sequence: [], turn_limit: null, communication: false },
    wires: [],
    equipment: [SPY, COMPARE, TWIN, FUSE],
    announced: [false, true, false],
    rows: [
      [slot('hidden', 'number:2'), slot('cut', 'number:5'), slot('hidden', 'number:9')],
      [slot('hidden', null), slot('marked', 'number:6'), slot('cut', 'number:11')],
      [slot('hidden', 'number:4'), slot('hidden', null), slot('cut', 'number:8')],
    ],
    log: [],
    log_len: 0,
    ...over,
  };
}

const names = ['Ola', 'Bot 2', 'Bot 3'];
const text: TextCtx = {
  me: 0,
  name: (s) => names[s],
  isBot: (s) => s > 0,
  equipment: [SPY, COMPARE, TWIN, FUSE],
};

const LEGAL: WireMove[] = [
  { kind: 'guess', target: 1, slot: 0, wire: 'number:2' },
  { kind: 'guess', target: 1, slot: 0, wire: 'number:9' },
  { kind: 'guess', target: 2, slot: 1, wire: 'number:9' },
  { kind: 'solo_cut', wire: 'number:9' },
  { kind: 'solo_cut', wire: 'number:2' },
  { kind: 'peek', equipment: 'example-spyglass', target: 1, slot: 0 },
  { kind: 'peek', equipment: 'example-spyglass', target: 2, slot: 1 },
  { kind: 'compare', equipment: 'cmp', a: { seat: 1, slot: 0 }, b: { seat: 2, slot: 1 } },
  { kind: 'compare', equipment: 'cmp', a: { seat: 0, slot: 0 }, b: { seat: 1, slot: 0 } },
  { kind: 'double_guess', equipment: 'twin', target: 1, slot: 0, wire: 'number:2', other: 'number:9' },
  { kind: 'announce', slot: 2 },
];

const EQ = [SPY, COMPARE, TWIN, FUSE];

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

describe('render model', () => {
  const rows = buildRows(view(), (s) => names[s]);

  it('shows my wires face up and the others face down', () => {
    expect(rows[0].mine).toBe(true);
    expect(rows[0].slots.map((s) => s.wire?.label)).toEqual(['2', '5', '9']);
    expect(rows[0].slots.every((s) => !s.peeked)).toBe(true);
    expect(rows[1].slots.map((s) => s.wire?.label)).toEqual([undefined, '6', '11']);
    expect(rows[1].slots[0].secret).toBe(false);
  });

  it('keeps info tokens and cut wires in place', () => {
    expect(rows[1].slots.map((s) => s.state)).toEqual(['hidden', 'marked', 'cut']);
    expect(rows[0].uncut).toBe(2);
    expect(rows[1].uncut).toBe(2);
    expect(rows[2].uncut).toBe(2);
  });

  it('marks a peeked wire of another seat', () => {
    expect(rows[2].slots[0].peeked).toBe(true);
    expect(rows[2].slots[0].wire?.label).toBe('4');
  });

  it('flags the active seat and announcements', () => {
    expect(rows.map((r) => r.active)).toEqual([true, false, false]);
    expect(rows.map((r) => r.announced)).toEqual([false, true, false]);
  });

  it('puts my row first and the others in seat order after me', () => {
    const r = buildRows(view({ player: 1 }), (s) => names[s]);
    expect(rowOrder(r, 1).map((x) => x.seat)).toEqual([1, 2, 0]);
  });

  it('bounds a face-down wire by its known neighbours', () => {
    const row = view().rows[1];
    expect(slotBounds(row, 0)).toEqual({ lo: -Infinity, hi: 6 });
    expect(slotBounds(view().rows[2], 1)).toEqual({ lo: 4, hi: 8 });
  });

  it('flags values that cannot fit the slot', () => {
    const opts = valueOptions(['number:9', 'number:2', 'number:5'], { lo: 4, hi: 8 });
    expect(opts.map((o) => [o.wire.key, o.plausible])).toEqual([
      ['number:2', false],
      ['number:5', true],
      ['number:9', false],
    ]);
  });
});

describe('legal move helpers', () => {
  it('lists solo cuts sorted', () => {
    expect(soloCutWires(LEGAL)).toEqual(['number:2', 'number:9']);
  });

  it('knows which equipment can be used now', () => {
    expect([...usableEquipment(LEGAL)].sort()).toEqual(['cmp', 'example-spyglass', 'twin']);
    expect(usableEquipment([{ kind: 'solo_cut', wire: 'number:1' }]).size).toBe(0);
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

describe('guess interaction', () => {
  it('only offers wires the server lists as legal targets', () => {
    expect([...pickable(LEGAL, initialUi(), EQ, 0)].sort()).toEqual(['1:0', '2:1']);
  });

  it('picks a wire, offers its legal values and builds the move', () => {
    let ui = tapSlot(initialUi(), LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    expect(ui.picks).toEqual([{ seat: 1, slot: 0 }]);
    expect(offeredValues(ui, LEGAL)).toEqual(['number:2', 'number:9']);
    expect(readyMove(ui, LEGAL, EQ)).toBeNull();
    ui = toggleValue(ui, 'number:9');
    expect(readyMove(ui, LEGAL, EQ)).toEqual({ kind: 'guess', target: 1, slot: 0, wire: 'number:9' });
  });

  it('keeps a single value for a guess and drops it when tapped again', () => {
    let ui = tapSlot(initialUi(), LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    ui = toggleValue(toggleValue(ui, 'number:2'), 'number:9');
    expect(ui.values).toEqual(['number:9']);
    expect(toggleValue(ui, 'number:9').values).toEqual([]);
  });

  it('ignores taps on wires that are not legal targets', () => {
    const ui = initialUi();
    expect(tapSlot(ui, LEGAL, EQ, { seat: 1, slot: 1 }, 0)).toBe(ui);
    expect(tapSlot(ui, LEGAL, EQ, { seat: 0, slot: 0 }, 0)).toBe(ui);
  });

  it('unpicks a wire tapped twice and resets the value on a new pick', () => {
    let ui = tapSlot(initialUi(), LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    ui = toggleValue(ui, 'number:2');
    expect(tapSlot(ui, LEGAL, EQ, { seat: 1, slot: 0 }, 0)).toMatchObject({ picks: [], values: [] });
    ui = tapSlot(ui, LEGAL, EQ, { seat: 2, slot: 1 }, 0);
    expect(ui).toMatchObject({ picks: [{ seat: 2, slot: 1 }], values: [] });
  });

  it('never builds a move the server did not list', () => {
    const ui: WireUi = { mode: { type: 'guess' }, picks: [{ seat: 2, slot: 1 }], values: ['number:2'] };
    expect(readyMove(ui, LEGAL, EQ)).toBeNull();
  });
});

describe('equipment interaction', () => {
  it('toggles a mode and drops the picks', () => {
    const on = setMode(initialUi(), { type: 'equip', id: 'example-spyglass' });
    expect(on.mode).toEqual({ type: 'equip', id: 'example-spyglass' });
    expect(setMode(on, { type: 'equip', id: 'example-spyglass' }).mode).toEqual({ type: 'guess' });
    expect(setMode(on, { type: 'equip', id: 'cmp' }).mode).toEqual({ type: 'equip', id: 'cmp' });
    expect(setMode(on, { type: 'announce' }).mode).toEqual({ type: 'announce' });
  });

  it('aims a single-target card at its own legal wires', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'example-spyglass' });
    expect([...pickable(LEGAL, ui, EQ, 0)].sort()).toEqual(['1:0', '2:1']);
    ui = tapSlot(ui, LEGAL, EQ, { seat: 2, slot: 1 }, 0);
    expect(readyMove(ui, LEGAL, EQ)).toEqual({ kind: 'peek', equipment: 'example-spyglass', target: 2, slot: 1 });
  });

  it('needs two wires for a pair card, and only offers partners for the second', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'cmp' });
    expect([...pickable(LEGAL, ui, EQ, 0)].sort()).toEqual(['0:0', '1:0', '2:1']);
    ui = tapSlot(ui, LEGAL, EQ, { seat: 0, slot: 0 }, 0);
    expect([...pickable(LEGAL, ui, EQ, 0)].sort()).toEqual(['0:0', '1:0', '2:1']);
    expect(readyMove(ui, LEGAL, EQ)).toBeNull();
    ui = tapSlot(ui, LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    expect(readyMove(ui, LEGAL, EQ)).toEqual({ kind: 'compare', equipment: 'cmp', a: { seat: 0, slot: 0 }, b: { seat: 1, slot: 0 } });
    // (0,0) and (2,1) are not a legal pair.
    const bad = tapSlot(tapSlot(setMode(initialUi(), { type: 'equip', id: 'cmp' }), LEGAL, EQ, { seat: 0, slot: 0 }, 0), LEGAL, EQ, { seat: 2, slot: 1 }, 0);
    expect(readyMove(bad, LEGAL, EQ)).toBeNull();
  });

  it('matches a pair picked in the reverse order', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'cmp' });
    ui = tapSlot(tapSlot(ui, LEGAL, EQ, { seat: 2, slot: 1 }, 0), LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    expect(readyMove(ui, LEGAL, EQ)).toMatchObject({ kind: 'compare', a: { seat: 1, slot: 0 }, b: { seat: 2, slot: 1 } });
  });

  it('names two values for a double guess', () => {
    let ui = setMode(initialUi(), { type: 'equip', id: 'twin' });
    ui = tapSlot(ui, LEGAL, EQ, { seat: 1, slot: 0 }, 0);
    expect(offeredValues(ui, LEGAL).sort()).toEqual(['number:2', 'number:9']);
    ui = toggleValue(ui, 'number:9');
    expect(readyMove(ui, LEGAL, EQ)).toBeNull();
    expect(offeredValues(ui, LEGAL)).toEqual(['number:2']);
    ui = toggleValue(ui, 'number:2');
    expect(readyMove(ui, LEGAL, EQ)).toMatchObject({ kind: 'double_guess', equipment: 'twin', wire: 'number:2', other: 'number:9' });
    expect(doubleValues(LEGAL, 'twin', { seat: 2, slot: 1 }, [])).toEqual([]);
  });

  it('announces one of my own wires', () => {
    let ui = setMode(initialUi(), { type: 'announce' });
    expect([...pickable(LEGAL, ui, EQ, 0)]).toEqual(['0:2']);
    ui = tapSlot(ui, LEGAL, EQ, { seat: 0, slot: 2 }, 0);
    expect(readyMove(ui, LEGAL, EQ)).toEqual({ kind: 'announce', slot: 2 });
  });
});

describe('log texts', () => {
  const ev = (e: object): WireLogEvent => ({ n: 1, ...e }) as WireLogEvent;

  it('describes a bot guess that hits', () => {
    expect(logText(ev({ type: 'guess', actor: 1, target: 2, slot: 2, wire: 'number:7', hit: true }), text)).toBe(
      'Bot 2 wskazał 3. kabel Bota 3: 7 – trafienie',
    );
  });

  it('names a human target and a human actor', () => {
    const t: TextCtx = { ...text, isBot: (s) => s === 2 };
    expect(logText(ev({ type: 'guess', actor: 0, target: 1, slot: 0, wire: 'number:4', hit: false }), t)).toBe(
      'Ola wskazał(a) 1. kabel gracza Bot 2: 4 – pudło',
    );
  });

  it('says "Twój" when the target is me and leaves out a secret value', () => {
    expect(logText(ev({ type: 'guess', actor: 1, target: 0, slot: 1, wire: null, hit: false }), text)).toBe(
      'Bot 2 wskazał Twój 2. kabel – pudło',
    );
  });

  it('describes solo cuts, announcements and absorbed failures', () => {
    expect(logText(ev({ type: 'solo_cut', actor: 2, wire: 'number:3', count: 4 }), text)).toBe(
      'Bot 3 przeciął samodzielnie wszystkie kable 3 (4)',
    );
    expect(logText(ev({ type: 'announce', actor: 0, slot: 1, wire: 'number:5' }), text)).toBe('Ola ujawnił(a) swój 2. kabel: 5');
    expect(logText(ev({ type: 'absorb', equipment: 'fuse' }), text)).toBe('Karta „Bezpiecznik” pochłonęła porażkę');
  });

  it('describes equipment: parity, compare, peek (no value) and double guess', () => {
    expect(
      logText(ev({ type: 'parity', actor: 1, equipment: 'p', target: 2, slot: 0, modulus: 2, residue: 1 }), text),
    ).toBe('Bot 2 użył karty „p”: 1. kabel Bota 3 jest nieparzysty');
    expect(
      logText(ev({ type: 'compare', actor: 0, equipment: 'cmp', a: { seat: 1, slot: 0 }, b: { seat: 2, slot: 1 }, or_equal: false, holds: true }), text),
    ).toBe('Ola użył(a) karty „Porównanie”: 1. kabel Bota 2 jest mniejszy niż 2. kabel Bota 3? – tak');
    const peek = logText(ev({ type: 'peek', actor: 1, equipment: 'example-spyglass', target: 0, slot: 2 }), text);
    expect(peek).toBe('Bot 2 zerknął (karta „Zerknięcie”) na Twój 3. kabel');
    expect(
      logText(ev({ type: 'double_guess', actor: 1, target: 2, slot: 0, wires: ['number:1', 'number:2'], hit: true, cut: 'number:2' }), text),
    ).toBe('Bot 2 wskazał podwójnie 1. kabel Bota 3: 1 lub 2 – trafienie (przecięto 2)');
  });

  it('describes the outcome and whose turn it is', () => {
    expect(outcomeText({ result: 'won' }).title).toBe('Wygraliście!');
    expect(outcomeText({ result: 'lost', cause: 'hazard' }).detail).toBe('Ujawniono niebezpieczny kabel.');
    expect(turnText(view(), text)).toBe('Twoja kolej');
    expect(turnText(view({ active: 1 }), text)).toBe('Kolej: Bot 2');
    expect(turnText(view({ active: null, outcome: { result: 'won' } }), text)).toBe('Wygraliście!');
  });
});

describe('rules and missions', () => {
  it('lists the rules in effect', () => {
    const notes = ruleNotes(
      view({
        toggles: { solo_cut: false, public_claims: false },
        rules: { hidden_tokens: true, sequence: [['number:1', 'number:2'], ['number:3']], turn_limit: 24, communication: true },
        wires: [
          { key: 'number:1', kind: 'number', value: 1, copies: 4, nameable: true, ends_game_on_cut: false },
          { key: 'number:2', kind: 'number', value: 2, copies: 4, nameable: true, ends_game_on_cut: false },
          { key: 'hazard:1.5', kind: 'hazard', value: null, copies: 1, nameable: false, ends_game_on_cut: true },
        ],
      }),
    );
    expect(notes.join('\n')).toContain('Kable numerowane 1–2, po 4');
    expect(notes.join('\n')).toContain('Samodzielne cięcie jest wyłączone.');
    expect(notes.join('\n')).toContain('Kolejność cięcia: 1–2 → 3.');
    expect(notes.join('\n')).toContain('Limit akcji: 24.');
  });

  it('translates built-in missions and falls back to the server text', () => {
    const m = { id: 'example-hazard', description: 'English', players: { min: 3, max: 5 } };
    expect(missionName(m)).toBe('Niebezpieczne kable');
    expect(missionDescription(m)).toContain('niebezpieczne');
    const custom = { id: 'mine', description: 'My own', players: { min: 2, max: 2 } };
    expect(missionName(custom)).toBe('mine');
    expect(missionDescription(custom)).toBe('My own');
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
