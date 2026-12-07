// Step-through log viewer of one traced game. Generic: it renders the engine trace
// (seats, actions, text) and the record's final scores, with no per-game code.

import { h } from './dom';
import { labApi, type GameLog, type GameRecord, type TraceStep } from './lab-api';

// ---- Pure helpers (tested) ----

/** Clamps a step index into 0..len-1 (0 for an empty trace). */
export function clampStep(i: number, len: number): number {
  if (len <= 0 || !Number.isFinite(i)) return 0;
  return Math.min(len - 1, Math.max(0, Math.trunc(i)));
}

/** New step index after a key press, or null when the key does not move. */
export function stepForKey(key: string, i: number, len: number): number | null {
  switch (key) {
    case 'ArrowLeft': return clampStep(i - 1, len);
    case 'ArrowRight': return clampStep(i + 1, len);
    case 'PageUp': return clampStep(i - 10, len);
    case 'PageDown': return clampStep(i + 10, len);
    case 'Home': return 0;
    case 'End': return clampStep(len - 1, len);
    default: return null;
  }
}

/** Compact one-line rendering of an action JSON value. */
export function actionText(a: unknown, max = 80): string {
  let s: string;
  if (a === null || a === undefined) s = '–';
  else if (typeof a === 'string') s = a;
  else if (typeof a !== 'object') s = String(a);
  else {
    const o = a as Record<string, unknown>;
    const keys = Array.isArray(a) ? [] : Object.keys(o);
    // Externally tagged enums ({"Play": {...}}) read best as "Play {...}".
    s = keys.length === 1 && typeof o[keys[0]] === 'object' && o[keys[0]] !== null
      ? `${keys[0]} ${JSON.stringify(o[keys[0]])}`
      : JSON.stringify(a);
  }
  return s.length > max ? `${s.slice(0, max - 1)}…` : s;
}

export interface StepView {
  n: number;
  total: number;
  seats: string;
  text: string;
  actions: string[];
  last: boolean;
}

/** What to show for step `i` of a trace; `null` when the trace is empty. */
export function describeStep(steps: TraceStep[], i: number): StepView | null {
  if (steps.length === 0) return null;
  const k = clampStep(i, steps.length);
  const s = steps[k];
  const actions = s.actions.map((a) => actionText(a));
  return {
    n: k + 1,
    total: steps.length,
    seats: s.seats.map((x) => `Miejsce ${x + 1}`).join(', '),
    text: s.text && s.text.trim() ? s.text : actions.join('; '),
    actions,
    last: k === steps.length - 1,
  };
}

/** How many steps each seat has acted in, up to and including step `upTo`. */
export function actingCounts(steps: TraceStep[], upTo: number, players: number): number[] {
  const out = Array.from({ length: players }, () => 0);
  for (let i = 0; i <= Math.min(upTo, steps.length - 1); i++) {
    for (const s of steps[i].seats) if (s >= 0 && s < players) out[s]++;
  }
  return out;
}

export function outcomeText(r: GameRecord): string {
  if (r.error) return `Błąd: ${r.error}`;
  if (r.step_limit) return 'Przekroczono limit kroków.';
  const w = r.winners.map((x) => `Miejsce ${x + 1}`).join(', ');
  return r.outcome ? `${r.outcome}${w ? ` (${w})` : ''}` : w ? `Wygrywa: ${w}` : 'Bez zwycięzcy';
}

// ---- View ----

/** Builds the viewer for a loaded log. `onClose` returns to the games list. */
export function logView(log: GameLog, profileLabel: (id: string) => string, onClose: () => void, onReplay?: (log: GameLog) => void): HTMLElement {
  const rec = log.record;
  const steps = rec.trace?.steps ?? [];
  let i = 0;
  const box = h('section.card-box.lab-log', { tabindex: '0' });
  const draw = () => {
    const v = describeStep(steps, i);
    const counts = actingCounts(steps, i, rec.scores.length);
    const go = (n: number) => { i = clampStep(n, steps.length); draw(); };
    box.replaceChildren(...[
      h('div.row', h('h3', `Gra ${rec.index + 1}, ziarno ${log.seed}`), rec.frames && onReplay ? h('button', { onclick: () => onReplay(log) }, 'Odtwórz') : null,
        h('button.secondary', { onclick: onClose }, 'Wróć do listy')),
      log.warning ? h('p.lab-warn', log.warning) : null,
      log.build_id !== log.run_build_id && !log.warning ? h('p.lab-warn', `Zapis z wersji ${log.run_build_id}, odtworzenie w ${log.build_id}.`) : null,
      !log.matches_stored ? h('p.lab-warn', 'Odtworzona gra różni się od zapisanej.') : null,
      h('p.lab-note', outcomeText(rec)),
      h('table.lab-table', h('tbody', rec.scores.map((sc, k) =>
        h('tr', { className: v && steps[i].seats.includes(k) ? 'acting' : '' },
          h('td', `Miejsce ${k + 1}`), h('td', profileLabel(rec.profiles[k] ?? '')),
          h('td', `wynik końcowy ${sc}`), h('td', `ruchy: ${counts[k]}`),
          h('td', rec.winners.includes(k) ? '★' : ''))))),
      v
        ? h('div.lab-step',
          h('div.row',
            h('button', { disabled: i === 0, onclick: () => go(i - 1) }, '←'),
            h('input', { type: 'range', min: 0, max: steps.length - 1, value: String(i), 'aria-label': 'Krok', oninput: (e: Event) => go(Number((e.target as HTMLInputElement).value)) }),
            h('button', { disabled: v.last, onclick: () => go(i + 1) }, '→'),
            h('span', `${v.n} / ${v.total}`)),
          h('p', h('b', v.seats), ': ', v.text),
          v.actions.length && v.text !== v.actions.join('; ') ? h('p.lab-note', v.actions.join('; ')) : null,
          v.last ? h('p.lab-note', 'Koniec gry.') : null)
        : h('p.lab-note', 'Brak zapisanych kroków.'),
    ].filter((n): n is HTMLElement => n !== null));
  };
  box.addEventListener('keydown', (e: KeyboardEvent) => {
    const n = stepForKey(e.key, i, steps.length);
    if (n === null) return;
    e.preventDefault();
    i = n;
    draw();
  });
  draw();
  return box;
}

/** Loads a log and resolves to its view, or rejects with the API error. */
export async function loadLog(runId: string, seed: string, profileLabel: (id: string) => string, onClose: () => void, onReplay?: (log: GameLog) => void): Promise<HTMLElement> {
  return logView(await labApi.log(runId, seed), profileLabel, onClose, onReplay);
}
