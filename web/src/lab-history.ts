// Run history, paired comparison and the games list of a run. Pure helpers first (tested).

import { h } from './dom';
import type { CompareResponse, DeltaStat, GameRecord, GamesList, GamesQuery, RunInfo } from './lab-api';
import { num, pct } from './lab-charts';

// ---- Pure helpers ----

export function runTitle(r: RunInfo): string {
  const s = r.scenario;
  return `${s.game}, ${s.players} graczy, ${r.done}/${r.total} gier`;
}

export function runDate(unix: number): string {
  const d = new Date(unix * 1000);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** Runs that can be compared with `ref`: finished, of the same game. */
export function comparableWith(runs: RunInfo[], ref: RunInfo): RunInfo[] {
  return runs.filter((r) => r.id !== ref.id && r.scenario.game === ref.scenario.game
    && (r.status === 'done' || r.status === 'cancelled'));
}

export function deleteBlocked(r: RunInfo): boolean {
  return r.status === 'running';
}

/** Plain-language verdict of one paired delta. */
export function deltaVerdict(label: string, what: string, d: DeltaStat, asPercent: boolean): string {
  const fmt = (x: number) => (asPercent ? `${num(Math.abs(x) * 100, 1)} p.p.` : num(Math.abs(x), 2));
  if (!d.significant) return `${label}: ${what} bez istotnej zmiany (${d.delta >= 0 ? '+' : '−'}${fmt(d.delta)} ± ${fmt(d.ci_half)}).`;
  return `${label}: ${what} ${d.delta > 0 ? 'wzrosło' : 'spadło'} o ${fmt(d.delta)} (± ${fmt(d.ci_half)}).`;
}

export interface DeltaRow { label: string; what: string; stat: DeltaStat; percent: boolean }

export function deltaRows(c: CompareResponse['comparison']): DeltaRow[] {
  const rows: DeltaRow[] = [];
  if (c.team) rows.push({ label: 'Drużyna', what: 'odsetek wygranych', stat: c.team, percent: true });
  for (const p of c.profiles) {
    if (p.win) rows.push({ label: p.label, what: 'odsetek wygranych', stat: p.win, percent: true });
    rows.push({ label: p.label, what: 'średni wynik', stat: p.score, percent: false });
  }
  return rows;
}

export const REASON_TEXT: Record<string, string> = { closest: 'Wyrównana', blowout: 'Pogrom', error: 'Błąd' };

/** Reason badges of a game record, the "interesting" reason first. */
export function reasonBadges(g: GameRecord): string[] {
  const out: string[] = [];
  if (g.interesting) out.push(REASON_TEXT[g.interesting.kind] ?? g.interesting.kind);
  if (g.error && !out.includes(REASON_TEXT.error)) out.push(REASON_TEXT.error);
  if (g.step_limit) out.push('Limit kroków');
  return out;
}

export const SORTS: { id: string; label: string }[] = [
  { id: 'interesting', label: 'Najciekawsze' },
  { id: 'index', label: 'Numer gry' },
  { id: 'steps', label: 'Długość' },
  { id: 'margin', label: 'Różnica punktów' },
];

/** Normalizes a games query: `order` is ignored by the API for the default sort. */
export function gamesQuery(q: GamesQuery): GamesQuery {
  const out: GamesQuery = { ...q };
  if (!out.sort || out.sort === 'interesting') delete out.order;
  return out;
}

export function pageRange(l: Pick<GamesList, 'total' | 'offset' | 'limit'>): string {
  if (l.total === 0) return '0';
  return `${l.offset + 1}–${Math.min(l.total, l.offset + l.limit)} z ${l.total}`;
}

// ---- Views ----

export interface HistoryHandlers {
  onOpen: (r: RunInfo) => void;
  onDelete: (r: RunInfo) => void;
  onCompare: (a: RunInfo, b: RunInfo) => void;
}

export function historyView(runs: RunInfo[], selected: RunInfo | null, hd: HistoryHandlers): HTMLElement {
  const rows = runs.map((r) => {
    const others = comparableWith(runs, r);
    const sel = h('select', { 'aria-label': 'Porównaj z' }, h('option', { value: '' }, 'Porównaj z…'),
      others.map((o) => h('option', { value: o.id }, `${runDate(o.created_at)} ${o.build_id}`))) as HTMLSelectElement;
    const compare = () => {
      const o = others.find((x) => x.id === sel.value);
      if (o) hd.onCompare(o, r);
    };
    return h('tr', { className: selected?.id === r.id ? 'sel' : '' },
      h('td', runDate(r.created_at)), h('td', runTitle(r)), h('td', r.status), h('td', r.build_id),
      h('td', h('button.secondary', { onclick: () => hd.onOpen(r) }, 'Otwórz'),
        others.length ? [sel, h('button.secondary', { onclick: compare }, 'Porównaj')] : null,
        h('button.secondary', { disabled: deleteBlocked(r), onclick: () => { if (confirm('Usunąć ten run?')) hd.onDelete(r); } }, 'Usuń')));
  });
  return h('section.card-box.lab-sec', h('h3', 'Historia runów'),
    runs.length ? h('table.lab-table', h('tbody', rows)) : h('p.lab-note', 'Brak runów.'),
    runs.length > 1 ? h('p.lab-note', 'Porównanie: wybierz starszy run („przed”) przy nowszym („po”).') : null);
}

export function compareView(c: CompareResponse): HTMLElement {
  const rows = deltaRows(c.comparison);
  const verdicts = c.comparison.verdicts.length ? c.comparison.verdicts : rows.map((r) => deltaVerdict(r.label, r.what, r.stat, r.percent));
  const f = (r: DeltaRow, x: number) => (r.percent ? pct(x, 1) : num(x));
  return h('section.card-box.lab-sec', h('h3', 'Porównanie runów'),
    h('p.lab-note', `Przed: ${c.a.build_id}, po: ${c.b.build_id}. Sparowane gry: ${c.comparison.paired_games}, pominięte: ${c.comparison.skipped}.`),
    c.warnings.length ? h('ul.lab-warn', c.warnings.map((w) => h('li', w))) : null,
    h('ul.lab-verdicts', verdicts.map((v) => h('li', v))),
    h('table.lab-table', h('tbody', rows.map((r) => h('tr', h('td', r.label), h('td', r.what),
      h('td', f(r, r.stat.a)), h('td', f(r, r.stat.b)),
      h('td', { className: r.stat.significant ? (r.stat.delta > 0 ? 'up' : 'down') : '' },
        `${r.stat.delta >= 0 ? '+' : ''}${f(r, r.stat.delta)} ± ${f(r, r.stat.ci_half)}`))))));
}

export interface GamesHandlers {
  onQuery: (q: GamesQuery) => void;
  onOpen: (g: GameRecord) => void;
  profiles: { id: string; label: string }[];
}

export function gamesView(list: GamesList, q: GamesQuery, hd: GamesHandlers): HTMLElement {
  const set = (patch: GamesQuery) => hd.onQuery(gamesQuery({ ...q, offset: 0, ...patch }));
  const label = (id: string) => hd.profiles.find((p) => p.id === id)?.label ?? id;
  const pick = (aria: string, key: keyof GamesQuery, opts: [string, string][]) =>
    h('select', { 'aria-label': aria, onchange: (e: Event) => set({ [key]: (e.target as HTMLSelectElement).value }) },
      opts.map(([v, t]) => h('option', { value: v, selected: String(q[key] ?? '') === v }, t)));
  return h('section.card-box.lab-sec', h('h3', 'Gry'),
    h('div.row.lab-filters',
      pick('Sortowanie', 'sort', SORTS.map((s): [string, string] => [s.id, s.label])),
      pick('Kierunek', 'order', [['asc', 'rosnąco'], ['desc', 'malejąco']]),
      pick('Wynik', 'status', [['', 'Wszystkie'], ['ok', 'Ukończone'], ['error', 'Błędy / limit']]),
      pick('Profil', 'profile', [['', 'Każdy profil'], ...hd.profiles.map((p): [string, string] => [p.id, p.label])])),
    h('table.lab-table', h('tbody', list.games.map((g) =>
      h('tr', h('td', `#${g.index + 1}`), h('td', g.profiles.map(label).join(', ')), h('td', g.scores.join(' / ')),
        h('td', `${g.steps} kr.`), h('td', reasonBadges(g).map((b) => h('span.lab-badge', b))),
        h('td', h('button.secondary', { onclick: () => hd.onOpen(g) }, 'Log')))))),
    h('div.row',
      h('button.secondary', { disabled: list.offset === 0, onclick: () => hd.onQuery({ ...q, offset: Math.max(0, list.offset - list.limit) }) }, '←'),
      h('span', pageRange(list)),
      h('button.secondary', { disabled: list.offset + list.limit >= list.total, onclick: () => hd.onQuery({ ...q, offset: list.offset + list.limit }) }, '→')));
}
