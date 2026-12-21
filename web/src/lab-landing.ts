// The "Lądowanie" panel of the lab (game id `crew-landing`): paste a track generator link, run the
// bots side by side and read win rates, loss causes, the approach per round and a replay log.
// Pure logic first (tested in lab-landing.test.ts), DOM below.

import { h } from './dom';
import { labApi, type GameRecord, type LabGame, type LabLimits, type LandingInspection, type RunDetail, type Scenario, type TraceStep } from './lab-api';
import { num, pct, rateChart } from './lab-charts';

export const LANDING_GAME = 'crew-landing';

export interface BotChoice { id: string; label: string; hint: string }

export const BOTS: BotChoice[] = [
  { id: 'zaloga', label: 'Załoga', hint: 'gra bez gadania, realistyczna' },
  { id: 'wyrocznia', label: 'Wyrocznia', hint: 'idealna komunikacja, górna granica' },
  { id: 'losowy', label: 'Losowy', hint: 'punkt odniesienia' },
];

export const HOW_TO_READ =
  'Jak to czytać: Wyrocznia = idealna komunikacja, górna granica szans. Załoga = gra bez gadania, ' +
  'realistyczna. Jeśli Załoga wygrywa blisko Wyroczni, scenariusz da się rozwiązać bez rozmowy; ' +
  'duża różnica oznacza, że o wyniku decyduje komunikacja, a nie same kości. Losowy to punkt odniesienia.';

const CAUSES: Record<string, string> = {
  spin: 'Korkociąg (oś za mocno przechylona)',
  collision: 'Zderzenie z samolotem',
  overshoot: 'Przelot za lotnisko',
  turn: 'Niedozwolony skręt',
  ground: 'Uderzenie w ziemię przed lotniskiem',
  missing_mandatory: 'Puste obowiązkowe pole (oś lub silniki)',
  landing_axis: 'Lądowanie: zła oś',
  landing_planes: 'Lądowanie: samoloty na drodze',
  landing_gear: 'Lądowanie: podwozie niewypuszczone',
  landing_flaps: 'Lądowanie: klapy niewypuszczone',
  landing_speed: 'Lądowanie: za duża prędkość',
  fuel_empty: 'Skończyło się paliwo',
  intern_unfinished: 'Niewykorzystani stażyści',
  ice_brakes_unfinished: 'Niedokończone hamulce lodowe',
};

const UNSUPPORTED: Record<string, string> = {
  skill1: 'umiejętności 1',
  skill2: 'umiejętności 2',
  'real time': 'czas rzeczywisty',
  alarm: 'alarm',
  silence: 'cisza w radiu',
  turbulence: 'turbulencje',
  'bad visibility': 'zła widoczność',
};

export function causeLabel(cause: string): string {
  return CAUSES[cause] ?? cause;
}

export function unsupportedLabel(id: string): string {
  return UNSUPPORTED[id] ?? id;
}

export function unsupportedWarning(ids: string[]): string | null {
  if (!ids.length) return null;
  return `Moduły pominięte w symulacji (gra ich nie rozgrywa): ${ids.map(unsupportedLabel).join(', ')}. Wyniki mogą być zawyżone.`;
}

/** True if the text looks like a generator link (or its hash). */
export function looksLikeLink(text: string): boolean {
  const t = text.trim();
  return /^https?:\/\/[^#]+#.+/i.test(t) || /^#.+/.test(t) || t.startsWith('(');
}

/** One run per chosen bot: the same link, track and seed, the bot on both seats. */
export function landingScenarios(
  bots: string[],
  opts: { link: string; track: string; effort: string; games: number; seed: number },
): Scenario[] {
  return bots.map((bot) => {
    const options: Scenario['options'] = { effort: opts.effort };
    if (opts.link.trim()) options.link = opts.link.trim();
    else options.scenario = 'training';
    if (opts.link.trim() && opts.track) options.track = opts.track;
    return { game: LANDING_GAME, players: 2, options, profiles: [bot, bot], seat_rotation: false, games: opts.games, seed: opts.seed };
  });
}

export function landingProblems(o: { link: string; games: number; bots: string[] }, limits: LabLimits): string[] {
  const out: string[] = [];
  if (o.link.trim() && !looksLikeLink(o.link)) out.push('To nie wygląda na link z generatora (https://skyteam.fly.dev/#…).');
  if (!o.bots.length) out.push('Wybierz co najmniej jednego bota.');
  if (!Number.isInteger(o.games) || o.games < 1 || o.games > limits.max_games) out.push(`Liczba gier: 1–${limits.max_games}.`);
  return out;
}

export interface LossBar { key: string; label: string; count: number; share: number }

/** Loss bars per (cause, round): the share of all lost games, biggest first. */
export function lossBars(records: GameRecord[]): LossBar[] {
  const counts = new Map<string, { cause: string; round: number; count: number }>();
  let lost = 0;
  for (const r of records) {
    if (r.error || r.winners.length > 0 || !r.outcome) continue;
    lost += 1;
    const round = r.metrics[0]?.round ?? 0;
    const key = `${r.outcome}@${round}`;
    const e = counts.get(key) ?? { cause: r.outcome, round, count: 0 };
    e.count += 1;
    counts.set(key, e);
  }
  return [...counts.entries()]
    .map(([key, e]) => ({
      key,
      label: `${causeLabel(e.cause)}, runda ${e.round}`,
      count: e.count,
      share: lost ? e.count / lost : 0,
    }))
    .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
}

/** Mean approach position after each round (`pos1`…): one value per round up to `rounds`. */
export function positionsByRound(metrics: Record<string, number>, rounds: number): number[] {
  const out: number[] = [];
  for (let k = 1; k <= rounds; k++) {
    const v = metrics[`pos${k}`];
    if (v === undefined) break;
    out.push(v);
  }
  return out;
}

export interface RoundLog { round: number; lines: string[] }

/** Groups the trace texts ("Runda N, pozycja P, oś A: …") by round. */
export function groupTrace(steps: TraceStep[]): RoundLog[] {
  const out: RoundLog[] = [];
  for (const s of steps) {
    const t = s.text ?? '';
    const m = /^Runda (\d+), pozycja (\d+), oś (-?\d+): (.*)$/.exec(t);
    const round = m ? Number(m[1]) : (out[out.length - 1]?.round ?? 1);
    const line = m ? `pozycja ${m[2]}, oś ${m[3]}: ${m[4]}` : t;
    let g = out[out.length - 1];
    if (!g || g.round !== round) {
      g = { round, lines: [] };
      out.push(g);
    }
    g.lines.push(line);
  }
  return out;
}

/** First lost and first won game of a batch. */
export function pickGames(records: GameRecord[]): { lost: GameRecord | null; won: GameRecord | null } {
  const ok = records.filter((r) => !r.error);
  return {
    lost: ok.find((r) => r.winners.length === 0) ?? null,
    won: ok.find((r) => r.winners.length > 0) ?? null,
  };
}

// ---- State ----

interface BotResult {
  bot: BotChoice;
  run: RunDetail;
  records: GameRecord[];
  lost: { rec: GameRecord; steps: TraceStep[] } | null;
  won: { rec: GameRecord; steps: TraceStep[] } | null;
}

const st = {
  link: '',
  track: '',
  effort: 'fast',
  games: 2000,
  seed: 1,
  bots: new Set(['zaloga', 'wyrocznia']),
  inspection: null as LandingInspection | null,
  inspectError: '',
  error: '',
  runs: [] as RunDetail[],
  results: [] as BotResult[],
  rounds: 7,
  timer: 0,
  busy: false,
  redraw: () => {},
};

async function inspect(): Promise<void> {
  st.inspection = null;
  st.inspectError = '';
  if (st.link.trim() && looksLikeLink(st.link)) {
    try {
      st.inspection = await labApi.inspectLanding(st.link.trim(), st.track || undefined);
      if (st.inspection.track && !st.track) st.track = st.inspection.track;
      if (st.inspection.rounds) st.rounds = st.inspection.rounds;
    } catch (e) {
      st.inspectError = e instanceof Error ? e.message : 'Nie można odczytać linku.';
    }
  }
  st.redraw();
}

async function fetchAll(runId: string, total: number): Promise<GameRecord[]> {
  const out: GameRecord[] = [];
  for (let offset = 0; offset < total && offset < 5000; offset += 500) {
    const page = await labApi.runGames(runId, { sort: 'index', limit: 500, offset });
    out.push(...page.games);
    if (page.games.length < 500) break;
  }
  return out;
}

async function loadLog(runId: string, rec: GameRecord | null): Promise<{ rec: GameRecord; steps: TraceStep[] } | null> {
  if (!rec) return null;
  const log = await labApi.log(runId, rec.seed);
  return { rec, steps: log.record.trace?.steps ?? [] };
}

async function finish(): Promise<void> {
  const results: BotResult[] = [];
  for (const run of st.runs) {
    const bot = BOTS.find((b) => b.id === run.scenario.profiles[0]) ?? BOTS[0];
    const records = await fetchAll(run.id, run.total);
    const { lost, won } = pickGames(records);
    results.push({ bot, run, records, lost: await loadLog(run.id, lost), won: await loadLog(run.id, won) });
  }
  st.results = results;
  st.busy = false;
  st.redraw();
}

function poll(ids: string[]): void {
  window.clearTimeout(st.timer);
  Promise.all(ids.map((id) => labApi.run(id)))
    .then((runs) => {
      st.runs = runs;
      st.redraw();
      if (runs.some((r) => r.status === 'queued' || r.status === 'running')) {
        st.timer = window.setTimeout(() => poll(ids), 1000);
      } else {
        finish().catch((e: unknown) => {
          st.error = e instanceof Error ? e.message : 'Błąd odczytu wyników.';
          st.busy = false;
          st.redraw();
        });
      }
    })
    .catch((e: unknown) => {
      st.error = e instanceof Error ? e.message : 'Brak połączenia z serwerem.';
      st.busy = false;
      st.redraw();
    });
}

async function start(limits: LabLimits): Promise<void> {
  const bots = BOTS.map((b) => b.id).filter((id) => st.bots.has(id));
  const problems = landingProblems({ link: st.link, games: st.games, bots }, limits);
  if (problems.length) {
    st.error = problems.join(' ');
    return st.redraw();
  }
  st.error = '';
  st.results = [];
  st.busy = true;
  st.redraw();
  try {
    const infos = [];
    for (const s of landingScenarios(bots, { link: st.link, track: st.track, effort: st.effort, games: st.games, seed: st.seed })) {
      infos.push(await labApi.startRun(s));
    }
    st.runs = infos.map((i) => ({ ...i, summary: null }));
    poll(infos.map((i) => i.id));
  } catch (e) {
    st.error = e instanceof Error ? e.message : 'Nie udało się uruchomić symulacji.';
    st.busy = false;
    st.redraw();
  }
}

// ---- Views ----

function field(label: string, input: HTMLElement, hint?: string): HTMLElement {
  return h('label.lab-field', h('span', label), input, hint ? h('small', hint) : null);
}

function builder(gameSelect: HTMLElement, limits: LabLimits): HTMLElement {
  const insp = st.inspection;
  const trackField =
    insp && insp.tracks.length > 1
      ? field('Tor (kod lotniska)', h('select', {
          id: 'landing-track',
          onchange: (e: Event) => ((st.track = (e.target as HTMLSelectElement).value), void inspect()),
        }, [h('option', { value: '' }, '— wybierz —'), ...insp.tracks.map((c) => h('option', { value: c, selected: c === st.track }, c))]),
        'Link zawiera kilka torów, wybierz jeden.')
      : null;
  return h(
    'section.card-box.lab-builder.landing-builder',
    h('h2', 'Lądowanie'),
    gameSelect,
    field('Link z generatora torów', h('input', {
      id: 'landing-link', type: 'text', value: st.link, placeholder: 'https://skyteam.fly.dev/#…', autocomplete: 'off',
      oninput: (e: Event) => (st.link = (e.target as HTMLInputElement).value),
      onchange: () => ((st.track = ''), void inspect()),
    }), 'Puste = wbudowany scenariusz treningowy.'),
    st.inspectError ? h('p.lab-err', st.inspectError) : null,
    trackField,
    insp?.error ? h('p.lab-err', insp.error) : null,
    insp && !insp.error && insp.track
      ? h('p.lab-note', `Tor ${insp.track}: ${insp.rounds ?? '?'} rund, lotnisko na polu ${insp.airport ?? '?'}.`)
      : null,
    insp && unsupportedWarning(insp.unsupported)
      ? h('p.lab-warn.landing-unsupported', unsupportedWarning(insp.unsupported))
      : null,
    h('fieldset.lab-seats', h('legend', 'Boty (po jednym przebiegu na bota)'),
      BOTS.map((b) => h('label.lab-field.inline', h('input', {
        type: 'checkbox', checked: st.bots.has(b.id), 'data-bot': b.id,
        onchange: (e: Event) => ((e.target as HTMLInputElement).checked ? st.bots.add(b.id) : st.bots.delete(b.id)),
      }), h('span', `${b.label}: ${b.hint}`)))),
    field('Wysiłek botów', h('select', {
      id: 'landing-effort',
      onchange: (e: Event) => (st.effort = (e.target as HTMLSelectElement).value),
    }, [['fast', 'Szybko'], ['normal', 'Normalnie'], ['deep', 'Dokładnie']].map(([v, l]) => h('option', { value: v, selected: v === st.effort }, l)))),
    field(`Liczba gier (maks. ${limits.max_games})`, h('input', {
      id: 'landing-games', type: 'number', min: 1, max: limits.max_games, value: String(st.games),
      oninput: (e: Event) => (st.games = Number((e.target as HTMLInputElement).value)),
    })),
    field('Ziarno', h('input', {
      type: 'number', min: 0, value: String(st.seed),
      oninput: (e: Event) => (st.seed = Number((e.target as HTMLInputElement).value)),
    })),
    st.error ? h('p.lab-err', st.error) : null,
    h('button', { id: 'landing-run', disabled: st.busy, onclick: () => void start(limits) }, st.busy ? 'Trwa symulacja…' : 'Uruchom symulację'),
    h('p.lab-note.landing-help', HOW_TO_READ),
  );
}

function progress(): HTMLElement | null {
  if (!st.busy || !st.runs.length) return null;
  return h('section.card-box.lab-progress', h('h2', 'Symulacja'), st.runs.map((r) => {
    const p = r.total > 0 ? Math.min(100, Math.round((r.done / r.total) * 100)) : 0;
    const bot = BOTS.find((b) => b.id === r.scenario.profiles[0])?.label ?? r.scenario.profiles[0];
    return h('div', h('p', `${bot}: ${r.done} / ${r.total} gier (${p}%)`),
      h('div.lab-prog', h('div.lab-prog-fill', { style: { width: `${p}%` } })));
  }));
}

function barRows(bars: LossBar[]): HTMLElement {
  const max = Math.max(0.01, ...bars.map((b) => b.share));
  return h('div.landing-bars', bars.slice(0, 12).map((b) =>
    h('div.landing-bar-row',
      h('span.landing-bar-label', b.label),
      h('div.landing-bar', h('i', { style: { width: `${(b.share / max) * 100}%` } })),
      h('span.landing-bar-val', `${b.count} (${pct(b.share, 0)})`))));
}

function replayView(title: string, entry: { rec: GameRecord; steps: TraceStep[] } | null): HTMLElement {
  if (!entry) return h('details.landing-replay', h('summary', `${title}: brak takiej gry w próbie`));
  const rounds = groupTrace(entry.steps);
  const cause = entry.rec.winners.length ? 'wygrana' : causeLabel(entry.rec.outcome ?? '?');
  return h('details.landing-replay', { open: true },
    h('summary', `${title} (ziarno ${entry.rec.seed}, ${cause})`),
    rounds.map((r) => h('div.landing-round', h('h4', `Runda ${r.round}`), h('ol', r.lines.map((l) => h('li', l))))));
}

function results(): HTMLElement | null {
  if (!st.results.length) return null;
  const out: HTMLElement[] = [];
  const wins = st.results
    .filter((r) => r.run.summary?.coop)
    .map((r) => ({ label: r.bot.label, stat: r.run.summary!.coop!.win }));
  out.push(h('section.card-box.lab-sec.landing-wins', h('h3', 'Odsetek wygranych'),
    rateChart(wins, 'Odsetek wygranych wg bota'),
    h('table.lab-table', h('tbody', wins.map((w) => h('tr', h('td', w.label),
      h('td', pct(w.stat.rate)), h('td', `95%: ${pct(w.stat.ci_low)}–${pct(w.stat.ci_high)}`), h('td', `${w.stat.successes} z ${w.stat.n}`))))),
    h('p.lab-note', 'Wąs: przedział ufności 95%.')));
  for (const r of st.results) {
    const s = r.run.summary;
    const warn: string[] = [];
    if (s && s.errors > 0) warn.push(`${s.errors} gier zakończyło się błędem.`);
    const bars = lossBars(r.records);
    out.push(h('section.card-box.lab-sec.landing-losses', h('h3', `Przyczyny porażek: ${r.bot.label}`),
      warn.length ? h('ul.lab-warn', warn.map((w) => h('li', w))) : null,
      bars.length ? barRows(bars) : h('p', 'Brak porażek w tej próbie.')));
  }
  const approach = st.results.map((r) => ({ r, pos: positionsByRound(r.run.summary?.profiles[0]?.metrics ?? {}, st.rounds) }));
  if (approach.some((a) => a.pos.length)) {
    const n = Math.max(...approach.map((a) => a.pos.length));
    out.push(h('section.card-box.lab-sec.landing-approach', h('h3', 'Pozycja na podejściu po każdej rundzie'),
      h('table.lab-table', h('thead', h('tr', h('th', 'Runda'), approach.map((a) => h('th', a.r.bot.label)))),
        h('tbody', Array.from({ length: n }, (_, i) => h('tr', h('td', String(i + 1)),
          approach.map((a) => h('td', a.pos[i] === undefined ? '' : num(a.pos[i]))))))),
      h('p.lab-note', 'Średnia pozycja (0 = lotnisko, mniej = bliżej). Po zakończeniu gry zostaje ostatnia pozycja.')));
  }
  for (const r of st.results) {
    out.push(h('section.card-box.lab-sec.landing-replays', h('h3', `Powtórki: ${r.bot.label}`),
      replayView('Przegrana gra', r.lost), replayView('Wygrana gra', r.won)));
  }
  return h('div.lab-dash', out);
}

export interface LandingDeps { gameSelect: HTMLElement; limits: LabLimits; redraw: () => void }

/** The whole Lądowanie panel; `deps.redraw` re-renders the lab page. */
export function landingPanel(deps: LandingDeps): HTMLElement {
  st.redraw = deps.redraw;
  return h('div.lab-grid.landing', builder(deps.gameSelect, deps.limits), progress(), results());
}

export function leaveLanding(): void {
  window.clearTimeout(st.timer);
}

export function isLandingGame(game: LabGame | undefined): boolean {
  return game?.game === LANDING_GAME;
}
