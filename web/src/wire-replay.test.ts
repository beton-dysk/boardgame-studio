import { describe, expect, it } from 'vitest';
import { parseReplay, replayFileName, replayView, stateAt, stepLines, type Frames, type Replay } from './wire-replay';

const status = { failures: 0, turn: 0, active: 0, marking: true, uses_left: [1], helper_used: [false, false], outcome: null };
const wire = (v: number) => ({ key: `number:${v}`, kind: 'number', value: v, copies: 2, nameable: true, ends_game_on_cut: false });
const slot = (w: number) => ({ wire: w, state: 'hidden' as const, mark: null });

const frames: Frames = {
  version: 1,
  setup: { mission: 'm', players: 2, failure_limit: 3, wires: [wire(1), wire(2)], equipment: ['peek'], helpers: [], helper_of: [], owners: [0, 1], start: 0 },
  initial: { ...status, stands: [[slot(0), slot(1)], [slot(0), slot(1)]] },
  steps: [
    {
      ...status,
      actor: 0,
      active: 1,
      events: [{ type: 'peek', actor: 0, card: 0, target: { stand: 1, slot: 1 } }],
      changes: [],
      uses_left: [0],
    },
    {
      ...status,
      actor: 1,
      marking: false,
      turn: 1,
      events: [{ type: 'guess', actor: 1, target: { stand: 0, slot: 0 }, own: { stand: 1, slot: 0 }, wire: 0, hit: true, no_token: false }],
      changes: [
        { stand: 0, slot: 0, wire: 0, state: 'cut', mark: null },
        { stand: 1, slot: 0, wire: 0, state: 'cut', mark: null },
      ],
      outcome: { result: 'won' },
    },
  ],
};

const replay: Replay = {
  format: 'boardgame-studio-replay',
  version: 1,
  game: 'wire-coop',
  run_id: 'r1',
  seed: '11400714819323198485',
  index: 0,
  build_id: 'b',
  profiles: ['a', 'b'],
  frames,
  info: { mission: null, equipment: [], helpers: [] },
};

describe('frame reducer', () => {
  it('applies changes and counters up to the position, without touching the frames', () => {
    expect(stateAt(frames, 0).stands[0][0].state).toBe('hidden');
    expect(stateAt(frames, 2).stands[0][0].state).toBe('cut');
    expect(stateAt(frames, 2).status.turn).toBe(1);
    expect(stateAt(frames, 1).status.uses_left).toEqual([0]);
    expect(stateAt(frames, 99).log).toHaveLength(2);
    expect(stateAt(frames, -1).log).toHaveLength(0);
    expect(frames.initial.stands[0][0].state).toBe('hidden');
  });

  it('maps wire and card ids in the log', () => {
    expect(stateAt(frames, 2).log).toMatchObject([
      { n: 0, type: 'peek', equipment: 'peek' },
      { n: 1, type: 'guess', wire: 'number:1' },
    ]);
  });

  it('hides the wires of others unless all are shown or the seat peeked', () => {
    expect(replayView(replay, 0, false).stands[1].map((s) => s.wire)).toEqual([null, null]);
    expect(replayView(replay, 1, false).stands[1].map((s) => s.wire)).toEqual([null, 'number:2']);
    expect(replayView(replay, 0, true).stands[1].map((s) => s.wire)).toEqual(['number:1', 'number:2']);
    expect(replayView(replay, 2, false).active).toBeNull();
  });

  it('turns up marked wires of others when all are shown', () => {
    const marked = structuredClone(replay);
    marked.frames.initial.stands[1][0] = { wire: 0, state: 'marked', mark: { value: 1, exact: false } };
    expect(replayView(marked, 0, true).stands[1][0]).toMatchObject({ state: 'hidden', wire: 'number:1' });
    expect(replayView(marked, 0, false).stands[1][0]).toMatchObject({ state: 'marked', wire: null });
  });

  it('writes one line per step', () => {
    const lines = stepLines(replay);
    expect(lines).toHaveLength(2);
    expect(lines[1]).toContain('trafienie');
  });
});

describe('replay file', () => {
  it('survives a round trip, keeping the u64 seed', () => {
    expect(parseReplay(JSON.stringify(replay))).toEqual(replay);
    expect(replayFileName(replay)).toBe('kable-r1-11400714819323198485.json');
  });

  it('rejects other and broken files', () => {
    expect(() => parseReplay('nope')).toThrow(/powtórki/);
    expect(() => parseReplay('{}')).toThrow(/powtórki/);
    expect(() => parseReplay(JSON.stringify({ ...replay, version: 2 }))).toThrow(/wersja/);
    const injected = structuredClone(replay);
    injected.frames.setup.wires[0].key = 'number:"><img>';
    expect(() => parseReplay(JSON.stringify(injected))).toThrow(/powtórki/);
    const broken = structuredClone(replay);
    broken.frames.initial.stands[0][0].wire = 9;
    expect(() => parseReplay(JSON.stringify(broken))).toThrow(/powtórki/);
  });
});
