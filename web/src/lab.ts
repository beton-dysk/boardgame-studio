// The /lab panel: login, scenario builder (generated from GET /api/lab/games), run progress and
// the results dashboard. Pure logic first (tested), DOM below.

import { h } from './dom';
import { labApi, LabError, type CompareResponse, type GameLog, type GamesList, type GamesQuery, type LabGame, type LabLimits, type OptionField, type OptionValue, type RunDetail, type RunInfo, type Scenario, type Summary } from './lab-api';
import { compareView, gamesView, historyView } from './lab-history';
import { loadLog } from './lab-log';
import { buildReplay, loadReplayInfo, parseReplay, replayScreen, type Frames, type Replay } from './wire-replay';
import { isLandingGame, landingPanel, leaveLanding } from './lab-landing';
import { histChart, lossShares, meanChart, num, pct, rateChart } from './lab-charts';

// ---- Pure logic ----

export function defaultOptions(game: LabGame): Record<string, OptionValue> {
  const out: Record<string, OptionValue> = {};
  for (const o of game.options) out[o.id] = o.default;
  return out;
}

/** Profiles for `n` seats: keeps the current picks, fills new seats with the first profile. */
export function fitProfiles(game: LabGame, current: string[], n: number): string[] {
  const ids = new Set(game.profiles.map((p) => p.id));
  const first = game.profiles[0]?.id ?? '';
  return Array.from({ length: n }, (_, i) => (ids.has(current[i]) ? current[i] : first));
}

export function defaultScenario(game: LabGame, limits: LabLimits): Scenario {
  const players = Math.min(game.players.max, Math.max(game.players.min, 3));
  return {
    game: game.game,
    players,
    options: defaultOptions(game),
    profiles: fitProfiles(game, [], players),
    seat_rotation: true,
    games: Math.min(500, limits.max_games),
    seed: 1,
  };
}

/** Polish problems with a scenario; empty when it can be sent. */
export function scenarioProblems(s: Scenario, game: LabGame, limits: LabLimits): string[] {
  const out: string[] = [];
  if (s.players < game.players.min || s.players > game.players.max) {
    out.push(`Liczba graczy: ${game.players.min}–${game.players.max}.`);
  }
  if (s.profiles.length !== s.players || s.profiles.some((p) => !game.profiles.some((g) => g.id === p))) {
    out.push('Wybierz profil dla każdego miejsca.');
  }
  if (!Number.isInteger(s.games) || s.games < 1 || s.games > limits.max_games) {
    out.push(`Liczba gier: 1–${limits.max_games}.`);
  }
  if (!Number.isSafeInteger(s.seed) || s.seed < 0) out.push('Ziarno: nieujemna liczba całkowita.');
  for (const o of game.options) {
    const v = s.options[o.id];
    if (o.type === 'int' && (typeof v !== 'number' || v < o.min || v > o.max)) out.push(`${o.label}: ${o.min}–${o.max}.`);
  }
  return out;
}

export function progressPct(r: { done: number; total: number }): number {
  return r.total > 0 ? Math.min(100, Math.round((r.done / r.total) * 100)) : 0;
}

export const ACTIVE = new Set(['queued', 'running']);

export const STATUS_TEXT: Record<string, string> = {
  queued: 'W kolejce',
  running: 'W toku',
  done: 'Gotowe',
  cancelled: 'Anulowane (wynik z rozegranych gier)',
  failed: 'Błąd zapisu',
};

export function errorText(e: unknown): string {
  if (e instanceof LabError) {
    if (e.code === 'unauthorized') return 'Złe hasło.';
    if (e.code === 'too_many_attempts') return 'Za dużo prób, spróbuj za minutę.';
    if (e.code === 'queue_full') return 'Kolejka jest pełna.';
    return e.message;
  }
  return 'Brak połączenia z serwerem.';
}

/** Metric ids of the stacked breakdown: the metrics every profile reports. */
export function stackMetricIds(summary: Summary): string[] {
  const [first, ...rest] = summary.profiles;
  if (!first) return [];
  return Object.keys(first.metrics).filter((id) => rest.every((p) => id in p.metrics));
}

// ---- State ----

const st = {
  authed: null as boolean | null,
  loginError: '',
  games: null as { games: LabGame[]; limits: LabLimits; build_id: string } | null,
  loadError: '',
  scenario: null as Scenario | null,
  run: null as RunDetail | null,
  error: '',
  timer: 0,
  runs: [] as RunInfo[],
  list: null as GamesList | null,
  query: {} as GamesQuery,
  compare: null as CompareResponse | null,
  logEl: null as HTMLElement | null,
  /** The replay screen; while set it takes the whole page. */
  replayEl: null as HTMLElement | null,
  load: { run: '', seed: '', error: '' },
  redraw: () => {},
};

const COLORS = ['#4f7cac', '#c97b3a', '#6a9f58', '#a45c9a', '#c2b04a', '#4aa3a3'];

function currentGame(): LabGame | undefined {
  return st.games?.games.find((g) => g.game === st.scenario?.game);
}

function selectGame(game: LabGame): void {
  if (st.games) st.scenario = defaultScenario(game, st.games.limits);
}

async function loadGames(): Promise<void> {
  st.loadError = '';
  try {
    st.games = await labApi.games();
    st.authed = true;
    void loadRuns();
    if (!st.scenario && st.games.games[0]) selectGame(st.games.games[0]);
  } catch (e) {
    if (e instanceof LabError && e.status === 401) st.authed = false;
    else if (e instanceof LabError && e.status === 404) st.loadError = 'Laboratorium jest wyłączone na tym serwerze.';
    else st.loadError = errorText(e);
  }
  st.redraw();
}

function poll(id: string): void {
  window.clearTimeout(st.timer);
  labApi
    .run(id)
    .then((r) => {
      st.run = r;
      st.redraw();
      if (ACTIVE.has(r.status)) st.timer = window.setTimeout(() => poll(id), 1000);
      else {
        void loadRuns();
        if (!st.list) void loadList();
      }
    })
    .catch((e: unknown) => {
      st.error = errorText(e);
      st.redraw();
    });
}

async function start(): Promise<void> {
  const game = currentGame();
  if (!game || !st.scenario || !st.games) return;
  const problems = scenarioProblems(st.scenario, game, st.games.limits);
  if (problems.length) {
    st.error = problems.join(' ');
    return st.redraw();
  }
  st.error = '';
  try {
    const info = await labApi.startRun(st.scenario);
    st.run = { ...info, summary: null };
    st.redraw();
    poll(info.id);
  } catch (e) {
    st.error = errorText(e);
    st.redraw();
  }
}

async function loadRuns(): Promise<void> {
  try {
    st.runs = await labApi.runs();
  } catch (e) {
    st.error = errorText(e);
  }
  st.redraw();
}

async function loadList(): Promise<void> {
  const r = st.run;
  if (!r || ACTIVE.has(r.status)) return;
  try {
    st.list = await labApi.runGames(r.id, st.query);
  } catch (e) {
    st.list = null;
    st.error = errorText(e);
  }
  st.redraw();
}

function openRun(info: RunInfo): void {
  st.run = { ...info, summary: null };
  st.list = null;
  st.logEl = null;
  st.compare = null;
  st.query = {};
  st.error = '';
  st.redraw();
  poll(info.id);
}

function showReplay(replay: Replay): void {
  st.load.error = '';
  st.replayEl = replayScreen(replay, () => ((st.replayEl = null), st.redraw()));
  st.redraw();
  window.scrollTo(0, 0);
}

function profileLabels(gameId: string | undefined): (id: string) => string {
  const g = st.games?.games.find((x) => x.game === gameId);
  return (id) => g?.profiles.find((p) => p.id === id)?.label ?? id;
}

async function openReplay(log: GameLog, label: (id: string) => string): Promise<void> {
  const frames = log.record.frames as Frames;
  showReplay(buildReplay(log, label, await loadReplayInfo(frames.setup.mission)));
}

async function openLog(seed: string): Promise<void> {
  const label = profileLabels(st.run?.scenario.game);
  try {
    st.logEl = await loadLog(st.run!.id, seed, label, () => ((st.logEl = null), st.redraw()), (log) => void openReplay(log, label));
  } catch (e) {
    st.error = errorText(e);
  }
  st.redraw();
}

/** Opens the replay of the game given by the pasted run id and seed. */
async function loadByIds(): Promise<void> {
  const run = st.load.run.trim();
  const seed = st.load.seed.trim();
  if (!run || !/^\d+$/.test(seed)) {
    st.load.error = 'Podaj id runu i ziarno gry (liczbę).';
    return st.redraw();
  }
  try {
    const log = await labApi.log(run, seed);
    if (!log.record.frames) st.load.error = 'Odtwarzanie na stole działa tylko dla gry w kable.';
    else return await openReplay(log, profileLabels((await labApi.run(run)).scenario.game));
  } catch (e) {
    st.load.error = errorText(e);
  }
  st.redraw();
}

async function loadFile(file: File): Promise<void> {
  try {
    showReplay(parseReplay(await file.text()));
  } catch (e) {
    st.load.error = e instanceof Error ? e.message : 'Nie można wczytać pliku.';
    st.redraw();
  }
}

async function runCompare(a: RunInfo, b: RunInfo): Promise<void> {
  try {
    st.compare = await labApi.compare(a.id, b.id);
    st.error = '';
  } catch (e) {
    st.error = errorText(e);
  }
  st.redraw();
}

async function removeRun(r: RunInfo): Promise<void> {
  try {
    await labApi.remove(r.id);
    if (st.run?.id === r.id) {
      st.run = null;
      st.list = null;
      st.logEl = null;
    }
    st.compare = null;
  } catch (e) {
    st.error = errorText(e);
  }
  await loadRuns();
}

// ---- Views ----

function loginView(): HTMLElement {
  const pw = h('input', { type: 'password', placeholder: 'Hasło', autocomplete: 'current-password' }) as HTMLInputElement;
  return h(
    'form.card-box.lab-login',
    {
      onsubmit: (e: Event) => {
        e.preventDefault();
        labApi
          .login(pw.value)
          .then(() => ((st.loginError = ''), loadGames()))
          .catch((err: unknown) => ((st.loginError = errorText(err)), st.redraw()));
      },
    },
    h('h2', 'Laboratorium: logowanie'),
    h('div.row', pw, h('button', { type: 'submit' }, 'Zaloguj')),
    st.loginError ? h('p.lab-err', st.loginError) : null,
  );
}

function optionInput(o: OptionField, game: LabGame): HTMLElement {
  const s = st.scenario!;
  const set = (v: OptionValue) => (s.options[o.id] = v);
  let input: HTMLElement;
  switch (o.type) {
    case 'enum':
      input = h(
        'select',
        { onchange: (e: Event) => set((e.target as HTMLSelectElement).value) },
        o.choices.map((c) => h('option', { value: c.id, selected: s.options[o.id] === c.id }, c.label)),
      );
      break;
    case 'int':
      input = h('input', {
        type: 'number', min: o.min, max: o.max, value: String(s.options[o.id]),
        oninput: (e: Event) => set(Number((e.target as HTMLInputElement).value)),
      });
      break;
    case 'bool':
      input = h('input', { type: 'checkbox', checked: s.options[o.id] === true, onchange: (e: Event) => set((e.target as HTMLInputElement).checked) });
      break;
    case 'multi': {
      const chosen = new Set(s.options[o.id] as string[]);
      input = h(
        'div.lab-multi',
        o.choices.map((c) =>
          h('label', h('input', {
            type: 'checkbox', checked: chosen.has(c.id),
            onchange: (e: Event) => {
              if ((e.target as HTMLInputElement).checked) chosen.add(c.id);
              else chosen.delete(c.id);
              set([...chosen]);
            },
          }), ` ${c.label}`),
        ),
      );
      break;
    }
  }
  void game;
  return h('label.lab-field', h('span', o.label), input, o.description ? h('small', o.description) : null);
}

function gameSelect(): HTMLElement {
  const g = st.games!;
  const s = st.scenario!;
  return h('label.lab-field', h('span', 'Gra'), h('select', {
    id: 'lab-game',
    onchange: (e: Event) => {
      const next = g.games.find((x) => x.game === (e.target as HTMLSelectElement).value);
      if (next) selectGame(next);
      st.redraw();
    },
  }, g.games.map((x) => h('option', { value: x.game, selected: x.game === s.game }, x.game))));
}

function builderView(): HTMLElement {
  const g = st.games!;
  const s = st.scenario!;
  const game = currentGame()!;
  const busy = !!st.run && ACTIVE.has(st.run.status);
  const num_ = (key: 'games' | 'seed', label: string, min: number, max?: number) =>
    h('label.lab-field', h('span', label), h('input', {
      type: 'number', min, max, value: String(s[key]),
      oninput: (e: Event) => (s[key] = Number((e.target as HTMLInputElement).value)),
    }));
  return h(
    'section.card-box.lab-builder',
    h('h2', 'Scenariusz'),
    gameSelect(),
    h('label.lab-field', h('span', 'Gracze'), h('input', {
      type: 'number', min: game.players.min, max: game.players.max, value: String(s.players),
      onchange: (e: Event) => {
        const n = Math.min(game.players.max, Math.max(game.players.min, Number((e.target as HTMLInputElement).value) || game.players.min));
        s.players = n;
        s.profiles = fitProfiles(game, s.profiles, n);
        st.redraw();
      },
    })),
    game.options.map((o) => optionInput(o, game)),
    h('fieldset.lab-seats', h('legend', 'Profile na miejscach'),
      s.profiles.map((p, i) => {
        const desc = game.profiles.find((x) => x.id === p)?.description;
        return h('div.lab-seat', h('span', `Miejsce ${i + 1}`),
          h('select', {
            onchange: (e: Event) => ((s.profiles[i] = (e.target as HTMLSelectElement).value), st.redraw()),
          }, game.profiles.map((x) => h('option', { value: x.id, selected: x.id === p }, x.label))),
          desc ? h('small', desc) : null);
      })),
    h('label.lab-field.inline', h('input', { type: 'checkbox', checked: s.seat_rotation, onchange: (e: Event) => (s.seat_rotation = (e.target as HTMLInputElement).checked) }), h('span', 'Rotacja miejsc (każdy profil siedzi wszędzie po równo)')),
    num_('games', `Liczba gier (maks. ${g.limits.max_games})`, 1, g.limits.max_games),
    num_('seed', 'Ziarno', 0),
    st.error ? h('p.lab-err', st.error) : null,
    h('button', { disabled: busy, onclick: () => void start() }, busy ? 'Trwa symulacja…' : 'Uruchom symulację'),
  );
}

function progressView(r: RunDetail): HTMLElement {
  const p = progressPct(r);
  return h(
    'section.card-box.lab-progress',
    h('h2', STATUS_TEXT[r.status] ?? r.status),
    h('div.lab-prog', { role: 'progressbar', 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-valuenow': p },
      h('div.lab-prog-fill', { style: { width: `${p}%` } })),
    h('p', `${r.done} / ${r.total} gier (${p}%)`),
    ACTIVE.has(r.status)
      ? h('button.secondary', { onclick: () => void labApi.cancel(r.id).then(() => poll(r.id)).catch((e: unknown) => ((st.error = errorText(e)), st.redraw())) }, 'Anuluj')
      : null,
    r.error ? h('p.lab-err', r.error) : null,
  );
}

function section(title: string, ...body: (Node | null)[]): HTMLElement {
  return h('section.card-box.lab-sec', h('h3', title), ...body);
}

function dashboard(r: RunDetail, game: LabGame | undefined): HTMLElement | null {
  const s = r.summary;
  if (!s) return null;
  const metricLabel = (id: string) => game?.metrics.find((m) => m.id === id)?.label ?? id;
  const out: (Node | null)[] = [];
  out.push(section('Wnioski', h('ul.lab-verdicts', s.verdicts.map((v) => h('li', v)))));
  const warn: string[] = [];
  if (s.errors > 0) warn.push(`${s.errors} gier zakończyło się błędem.`);
  if (s.step_limits > 0) warn.push(`${s.step_limits} gier przekroczyło limit kroków.`);
  if (r.status === 'cancelled') warn.push(`Run anulowany: wynik z ${s.games} rozegranych gier.`);
  if (warn.length) out.push(section('Ostrzeżenia', h('ul.lab-warn', warn.map((w) => h('li', w)))));

  if (s.coop) {
    out.push(section('Wygrane drużyny', rateChart([{ label: 'Drużyna', stat: s.coop.win }], 'Odsetek wygranych drużyny'),
      h('p.lab-note', `${s.coop.win.successes} z ${s.coop.win.n} gier, przedział ufności 95%.`)));
    const losses = lossShares(s.coop.loss_causes);
    if (losses.length) {
      out.push(section('Przyczyny porażek', h('table.lab-table', h('tbody', losses.map((l) =>
        h('tr', h('td', l.cause), h('td', String(l.count)), h('td', pct(l.share, 0))))))));
    }
  } else {
    const wins = s.profiles.filter((p) => p.win).map((p) => ({ label: p.label, stat: p.win! }));
    if (wins.length) out.push(section('Wygrane wg profilu', rateChart(wins, 'Odsetek wygranych wg profilu'), h('p.lab-note', 'Słupek: odsetek wygranych, wąs: przedział 95%, linia przerywana: uczciwy udział.')));
  }
  const seatWins = s.seats.filter((x) => x.win).map((x) => ({ label: `Miejsce ${x.seat + 1}`, stat: x.win! }));
  if (seatWins.length && !s.coop) out.push(section('Wygrane wg miejsca', rateChart(seatWins, 'Odsetek wygranych wg miejsca')));

  const ids = stackMetricIds(s);
  out.push(section(s.coop ? 'Średni wynik wg profilu' : 'Średni wynik wg profilu',
    meanChart(s.profiles.map((p) => ({ label: p.label, mean: p.score, stack: Object.fromEntries(ids.map((id) => [id, p.metrics[id]])) })), COLORS, 'Średni wynik wg profilu'),
    ids.length ? h('p.lab-legend', ids.map((id, i) => h('span', h('i', { style: { background: COLORS[i % COLORS.length] } }), metricLabel(id)))) : null));
  if (s.score_histogram) out.push(section('Rozkład wyników', histChart(s.score_histogram, 'Histogram wyników')));
  if (s.length) out.push(section('Długość gry', h('p', `Średnio ${num(s.length.mean)} kroków, mediana ${num(s.length.median)}, od ${s.length.min} do ${s.length.max}.`)));
  return h('div.lab-dash', out);
}

function replayLoadView(): HTMLElement {
  const field = (key: 'run' | 'seed', label: string) =>
    h('label.lab-field', h('span', label), h('input', {
      type: 'text', value: st.load[key], autocomplete: 'off', inputmode: key === 'seed' ? 'numeric' : 'text',
      oninput: (e: Event) => (st.load[key] = (e.target as HTMLInputElement).value),
    }));
  return h(
    'section.card-box.lab-load',
    h('h2', 'Obejrzyj grę'),
    h('form', { onsubmit: (e: Event) => (e.preventDefault(), void loadByIds()) },
      field('run', 'Id runu'), field('seed', 'Ziarno gry'), h('button', { type: 'submit' }, 'Odtwórz')),
    h('label.lab-field', h('span', 'albo wczytaj zapisaną powtórkę (JSON)'), h('input', {
      type: 'file', accept: '.json,application/json',
      onchange: (e: Event) => {
        const file = (e.target as HTMLInputElement).files?.[0];
        if (file) void loadFile(file);
      },
    })),
    st.load.error ? h('p.lab-err', st.load.error) : null,
  );
}

function view(): HTMLElement {
  const head = h('header.top', h('a.brand', { href: '/', onclick: (e: Event) => (e.preventDefault(), history.pushState(null, '', '/'), window.dispatchEvent(new PopStateEvent('popstate'))) }, 'Planszówki'), h('div.title', 'Laboratorium'));
  if (st.replayEl) return h('div.page.lab-page.lab-replaying', head, st.replayEl);
  let body: HTMLElement;
  if (st.loadError) body = h('p.lab-err', st.loadError);
  else if (st.authed === null) body = h('p', 'Ładowanie…');
  else if (!st.authed) body = loginView();
  else if (!st.games || !st.scenario) body = h('p', 'Ładowanie…');
  else {
    const game = currentGame();
    if (isLandingGame(game)) {
      body = h('div', landingPanel({ gameSelect: gameSelect(), limits: st.games.limits, redraw: st.redraw }),
        replayLoadView(), historyView(st.runs, st.run, { onOpen: openRun, onDelete: (r) => void removeRun(r), onCompare: (a, b) => void runCompare(a, b) }));
      return h('div.page.lab-page', head, h('main.lab', body));
    }
    body = h('div.lab-grid', builderView(), st.run ? progressView(st.run) : null, st.run ? dashboard(st.run, game) : null,
      st.compare ? compareView(st.compare) : null,
      st.logEl ?? (st.list ? gamesView(st.list, st.query, {
        profiles: game?.profiles ?? [],
        onQuery: (q) => ((st.query = q), void loadList()),
        onOpen: (g) => void openLog(g.seed),
      }) : null),
      replayLoadView(),
      historyView(st.runs, st.run, { onOpen: openRun, onDelete: (r) => void removeRun(r), onCompare: (a, b) => void runCompare(a, b) }));
  }
  return h('div.page.lab-page', head, h('main.lab', body));
}

/** Renders the lab into `root`; `redraw` is called by `main.ts` and re-called by the panel itself. */
export function renderLab(root: HTMLElement): void {
  st.redraw = () => {
    if (!document.body.contains(root)) return;
    root.replaceChildren(view());
  };
  st.redraw();
  if (st.authed === null || (st.authed && !st.games)) void loadGames();
  if (st.authed) void loadRuns();
}

export function leaveLab(): void {
  window.clearTimeout(st.timer);
  leaveLanding();
}
