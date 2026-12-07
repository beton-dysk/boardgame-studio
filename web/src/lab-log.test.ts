import { describe, expect, it } from 'vitest';
import { parseLabJson, type CompareResponse, type DeltaStat, type GameRecord, type RunInfo, type TraceStep } from './lab-api';
import { comparableWith, deltaRows, deltaVerdict, gamesQuery, pageRange, reasonBadges } from './lab-history';
import { actingCounts, actionText, clampStep, describeStep, outcomeText, stepForKey } from './lab-log';

// A civ-draft style trace (simultaneous picks) and a wire-coop style one (single seat, text only).
const civ: TraceStep[] = [
  { seats: [0, 1, 2], actions: [{ Pick: { card: 4 } }, { Pick: { card: 7 } }, { Pick: { card: 1 } }], text: null },
  { seats: [0, 1, 2], actions: ['Pass', 'Pass', 'Pass'], text: 'Wszyscy pasują' },
];
const wire: TraceStep[] = [
  { seats: [1], actions: [{ cut: { target: 2, wire: 3 } }], text: 'Miejsce 2 przecina przewód 3' },
  { seats: [0], actions: [{ cut: { target: 1, wire: 0 } }], text: null },
  { seats: [2], actions: [], text: '' },
];

describe('step navigation', () => {
  it('clamps indices', () => {
    expect(clampStep(-3, 5)).toBe(0);
    expect(clampStep(9, 5)).toBe(4);
    expect(clampStep(2.7, 5)).toBe(2);
    expect(clampStep(1, 0)).toBe(0);
    expect(clampStep(NaN, 5)).toBe(0);
  });
  it('maps keys to steps', () => {
    expect(stepForKey('ArrowRight', 0, 3)).toBe(1);
    expect(stepForKey('ArrowRight', 2, 3)).toBe(2);
    expect(stepForKey('ArrowLeft', 0, 3)).toBe(0);
    expect(stepForKey('End', 0, 3)).toBe(2);
    expect(stepForKey('Home', 2, 3)).toBe(0);
    expect(stepForKey('PageDown', 0, 30)).toBe(10);
    expect(stepForKey('x', 0, 3)).toBeNull();
  });
});

describe('step description', () => {
  it('describes a civ-draft step from actions when there is no text', () => {
    const v = describeStep(civ, 0)!;
    expect(v).toMatchObject({ n: 1, total: 2, last: false, seats: 'Miejsce 1, Miejsce 2, Miejsce 3' });
    expect(v.text).toContain('Pick {"card":4}');
  });
  it('prefers the trace text and flags the last step', () => {
    const v = describeStep(civ, 5)!;
    expect(v.text).toBe('Wszyscy pasują');
    expect(v.last).toBe(true);
  });
  it('describes wire-coop steps with and without text', () => {
    expect(describeStep(wire, 0)!.text).toBe('Miejsce 2 przecina przewód 3');
    expect(describeStep(wire, 1)!.text).toContain('cut');
    expect(describeStep(wire, 2)!.text).toBe('');
  });
  it('returns null for an empty trace', () => {
    expect(describeStep([], 0)).toBeNull();
  });
  it('shortens long actions', () => {
    expect(actionText({ a: 'x'.repeat(200) }, 20).length).toBe(20);
    expect(actionText(null)).toBe('–');
    expect(actionText(5)).toBe('5');
  });
  it('counts moves per seat up to a step', () => {
    expect(actingCounts(wire, 1, 3)).toEqual([1, 1, 0]);
    expect(actingCounts(wire, 9, 3)).toEqual([1, 1, 1]);
  });
});

const rec = (over: Partial<GameRecord>): GameRecord => ({
  seed: '11400714819323198485', index: 0, profiles: ['a', 'b'], scores: [3, 2], metrics: [], winners: [0],
  outcome: null, steps: 10, error: null, step_limit: false, margin: 1, interesting: null, ...over,
});

describe('game records', () => {
  it('badges interesting, error and step-limit games', () => {
    expect(reasonBadges(rec({}))).toEqual([]);
    expect(reasonBadges(rec({ interesting: { kind: 'closest', note: '' } }))).toEqual(['Wyrównana']);
    expect(reasonBadges(rec({ error: 'x', step_limit: true }))).toEqual(['Błąd', 'Limit kroków']);
    expect(reasonBadges(rec({ error: 'x', interesting: { kind: 'error', note: '' } }))).toEqual(['Błąd']);
  });
  it('describes outcomes', () => {
    expect(outcomeText(rec({}))).toBe('Wygrywa: Miejsce 1');
    expect(outcomeText(rec({ winners: [], outcome: 'Alarm' }))).toBe('Alarm');
    expect(outcomeText(rec({ error: 'boom' }))).toBe('Błąd: boom');
  });
  it('drops order for the default sort', () => {
    expect(gamesQuery({ sort: 'interesting', order: 'desc' })).toEqual({ sort: 'interesting' });
    expect(gamesQuery({ sort: 'steps', order: 'desc' })).toEqual({ sort: 'steps', order: 'desc' });
  });
  it('formats page ranges', () => {
    expect(pageRange({ total: 120, offset: 50, limit: 50 })).toBe('51–100 z 120');
    expect(pageRange({ total: 0, offset: 0, limit: 50 })).toBe('0');
  });
});

describe('u64 seeds', () => {
  it('keeps large seeds exact as strings', () => {
    const o = parseLabJson('{"seed": 11400714819323198485, "scenario": {"seed": 1}, "games": [{"seed":18446744073709551615}]}') as {
      seed: string; scenario: { seed: number }; games: { seed: string }[];
    };
    expect(o.seed).toBe('11400714819323198485');
    expect(o.scenario.seed).toBe(1);
    expect(o.games[0].seed).toBe('18446744073709551615');
  });
});

const run = (id: string, game: string, status: RunInfo['status']): RunInfo => ({
  id, status, created_at: 0, started_at: null, finished_at: null, build_id: 'x',
  scenario: { game, players: 3, options: {}, profiles: [], seat_rotation: true, games: 10, seed: 1 }, total: 10, done: 10, error: null,
});
const delta = (over: Partial<DeltaStat>): DeltaStat => ({ n: 100, a: 0.3, b: 0.4, delta: 0.1, ci_half: 0.05, significant: true, ...over });

describe('compare', () => {
  it('offers only finished runs of the same game', () => {
    const runs = [run('1', 'g', 'done'), run('2', 'g', 'done'), run('3', 'h', 'done'), run('4', 'g', 'running'), run('5', 'g', 'cancelled')];
    expect(comparableWith(runs, runs[0]).map((r) => r.id)).toEqual(['2', '5']);
  });
  it('words verdicts in plain language', () => {
    expect(deltaVerdict('P1', 'odsetek wygranych', delta({}), true)).toBe('P1: odsetek wygranych wzrosło o 10,0 p.p. (± 5,0 p.p.).');
    expect(deltaVerdict('P1', 'średni wynik', delta({ delta: -2, ci_half: 1 }), false)).toContain('spadło o 2,00');
    expect(deltaVerdict('P1', 'średni wynik', delta({ significant: false, delta: 0.2, ci_half: 1 }), false)).toContain('bez istotnej zmiany');
  });
  it('builds rows for coop (team) and competitive (profiles)', () => {
    const base: CompareResponse['comparison'] = { paired_games: 1, skipped: 0, profiles: [], team: delta({}), verdicts: [] };
    expect(deltaRows(base).map((r) => r.label)).toEqual(['Drużyna']);
    const comp = { ...base, team: null, profiles: [{ profile: 'a', label: 'A', win: delta({}), score: delta({}) }] };
    expect(deltaRows(comp).map((r) => r.what)).toEqual(['odsetek wygranych', 'średni wynik']);
  });
});
