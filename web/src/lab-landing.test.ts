import { describe, expect, it } from 'vitest';
import type { GameRecord, TraceStep } from './lab-api';
import { groupTrace, landingProblems, landingScenarios, looksLikeLink, lossBars, pickGames, positionsByRound, unsupportedWarning } from './lab-landing';

const limits = { max_games: 5000, max_runs: 10, max_queue: 4, threads: 2 };

function rec(outcome: string, round: number, win = false, seed = '1'): GameRecord {
  return {
    seed, index: 0, profiles: [], scores: [], metrics: [{ round }, { round }], winners: win ? [0, 1] : [],
    outcome, steps: 1, error: null, step_limit: false, margin: null, interesting: null,
  };
}

describe('landing links', () => {
  it('recognizes generator links', () => {
    expect(looksLikeLink('https://skyteam.fly.dev/#(a:1)')).toBe(true);
    expect(looksLikeLink('#(a:1)')).toBe(true);
    expect(looksLikeLink('hello')).toBe(false);
    expect(looksLikeLink('https://skyteam.fly.dev/')).toBe(false);
  });
  it('builds one scenario per bot', () => {
    const s = landingScenarios(['zaloga', 'wyrocznia'], { link: ' #(x) ', track: 'POZ', effort: 'fast', games: 2000, seed: 3 });
    expect(s).toHaveLength(2);
    expect(s[1].profiles).toEqual(['wyrocznia', 'wyrocznia']);
    expect(s[0].options).toEqual({ effort: 'fast', link: '#(x)', track: 'POZ' });
    expect(s[0].seat_rotation).toBe(false);
  });
  it('falls back to the training scenario without a link', () => {
    expect(landingScenarios(['losowy'], { link: '', track: '', effort: 'fast', games: 1, seed: 1 })[0].options.scenario).toBe('training');
  });
  it('reports problems', () => {
    expect(landingProblems({ link: 'x', games: 10, bots: ['zaloga'] }, limits)).toHaveLength(1);
    expect(landingProblems({ link: '', games: 0, bots: [] }, limits)).toHaveLength(2);
    expect(landingProblems({ link: '', games: 10, bots: ['zaloga'] }, limits)).toEqual([]);
  });
  it('warns about unsupported modules', () => {
    expect(unsupportedWarning([])).toBeNull();
    expect(unsupportedWarning(['alarm', 'real time'])).toContain('alarm, czas rzeczywisty');
  });
});

describe('landing results', () => {
  it('counts losses per cause and round', () => {
    const bars = lossBars([rec('landing_speed', 7), rec('landing_speed', 7), rec('collision', 3), rec('won', 7, true)]);
    expect(bars[0]).toMatchObject({ count: 2, label: 'Lądowanie: za duża prędkość, runda 7' });
    expect(bars[0].share).toBeCloseTo(2 / 3);
    expect(bars).toHaveLength(2);
  });
  it('reads the positions per round', () => {
    expect(positionsByRound({ pos1: 6, pos2: 5, pos3: 4 }, 2)).toEqual([6, 5]);
    expect(positionsByRound({}, 7)).toEqual([]);
  });
  it('picks a lost and a won game', () => {
    const p = pickGames([rec('won', 7, true, '5'), rec('spin', 2, false, '6')]);
    expect(p.won?.seed).toBe('5');
    expect(p.lost?.seed).toBe('6');
  });
  it('groups the trace by round', () => {
    const step = (text: string): TraceStep => ({ seats: [0], actions: [], text });
    const g = groupTrace([
      step('Runda 1, pozycja 6, oś 0: Pilot kładzie 3 na: oś'),
      step('Runda 1, pozycja 6, oś 0: Drugi pilot kładzie 4 na: silniki'),
      step('Runda 2, pozycja 5, oś 1: Pilot kładzie 1 na: radio'),
    ]);
    expect(g.map((r) => [r.round, r.lines.length])).toEqual([[1, 2], [2, 1]]);
    expect(g[0].lines[0]).toBe('pozycja 6, oś 0: Pilot kładzie 3 na: oś');
  });
});
