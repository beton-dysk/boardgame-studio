import { describe, expect, it } from 'vitest';
import type { LabGame, LabLimits, RateStat, Summary } from './lab-api';
import { histBins, lossShares, pct, rateAxisMax, rateBar, stackSegments } from './lab-charts';
import { defaultScenario, fitProfiles, progressPct, scenarioProblems, stackMetricIds } from './lab';

const game: LabGame = {
  game: 'wire-coop',
  outcome: 'coop',
  players: { min: 2, max: 5 },
  options: [
    { id: 'mission', label: 'Misja', description: '', type: 'enum', choices: [{ id: 'a', label: 'A' }], default: 'a' },
    { id: 'lvl', label: 'Poziom', description: '', type: 'int', min: 1, max: 3, default: 2 },
  ],
  profiles: [
    { id: 'p1', label: 'P1', description: '' },
    { id: 'p2', label: 'P2', description: '' },
  ],
  metrics: [],
};
const limits: LabLimits = { max_games: 1000, max_runs: 30, max_queue: 10, threads: 2 };

const rate = (over: Partial<RateStat>): RateStat => ({
  successes: 0, n: 100, rate: 0.3, ci_low: 0.22, ci_high: 0.4, baseline: 1 / 3, significant: false, significance: 'none', ...over,
});

describe('rate bars', () => {
  it('keeps CI and baseline inside 0..1 and around the rate', () => {
    const b = rateBar(rate({ rate: 0.05, ci_low: -0.1, ci_high: 1.2, baseline: 2 }));
    expect(b).toEqual({ rate: 0.05, lo: 0, hi: 1, baseline: 1 });
    expect(rateBar(rate({ baseline: null })).baseline).toBeNull();
  });
  it('picks a round axis above every CI and baseline', () => {
    expect(rateAxisMax([rate({ ci_high: 0.4, baseline: 0.33 })])).toBe(0.5);
    expect(rateAxisMax([rate({ ci_high: 0.05, baseline: null })])).toBe(0.1);
    expect(rateAxisMax([rate({ ci_high: 0.9 })])).toBe(1);
  });
  it('formats percents with a decimal comma', () => {
    expect(pct(0.1234)).toBe('12,3%');
  });
});

describe('histogram, stacks and losses', () => {
  it('labels bins with inclusive ranges', () => {
    expect(histBins({ min: 10, bin_width: 5, counts: [1, 2] })).toEqual([
      { from: 10, to: 14, count: 1 },
      { from: 15, to: 19, count: 2 },
    ]);
  });
  it('stacks only positive values', () => {
    const { segments, total } = stackSegments({ a: 2, b: 0, c: -1, d: 3 });
    expect(total).toBe(5);
    expect(segments).toEqual([
      { id: 'a', value: 2, start: 0 },
      { id: 'd', value: 3, start: 2 },
    ]);
  });
  it('ranks loss causes', () => {
    const l = lossShares({ x: 1, y: 3 });
    expect(l[0]).toEqual({ cause: 'y', count: 3, share: 0.75 });
    expect(lossShares({})).toEqual([]);
  });
});

describe('scenario builder', () => {
  it('is generated from the schema', () => {
    const s = defaultScenario(game, limits);
    expect(s.players).toBe(3);
    expect(s.options).toEqual({ mission: 'a', lvl: 2 });
    expect(s.profiles).toEqual(['p1', 'p1', 'p1']);
    expect(scenarioProblems(s, game, limits)).toEqual([]);
  });
  it('keeps picks when the player count changes', () => {
    expect(fitProfiles(game, ['p2', 'zzz'], 3)).toEqual(['p2', 'p1', 'p1']);
  });
  it('reports problems', () => {
    const s = { ...defaultScenario(game, limits), games: 5000, players: 9, seed: -1 };
    expect(scenarioProblems(s, game, limits).length).toBe(4);
  });
  it('computes progress', () => {
    expect(progressPct({ done: 1, total: 3 })).toBe(33);
    expect(progressPct({ done: 0, total: 0 })).toBe(0);
  });
  it('stacks metrics reported by every profile', () => {
    const s = { profiles: [{ metrics: { a: 1, b: 2 } }, { metrics: { a: 1 } }] } as unknown as Summary;
    expect(stackMetricIds(s)).toEqual(['a']);
  });
});
