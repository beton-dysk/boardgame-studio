// Replay of a traced wire-coop lab game on the real table, from `record.frames`
// (docs/lab-api.md). Pure logic first (the frame reducer and the replay file,
// tested), DOM below.

import { h } from './dom';
import type { GameLog } from './lab-api';
import { listGames } from './net';
import type { EquipmentInfo, HelperInfo, MissionInfo, Spot, WireDef, WireLogEvent, WireOutcome, WireSlot, WireView } from './types';
import { initialUi, logText, outcomeText, type TextCtx } from './wire';
import { wireDefsSvg } from './wire-svg';
import { tableView, tbl } from './wire-table';
import type { WireTableCtx } from './wire-ui';

// ---- Frames (docs/lab-api.md) ----

export interface FrameSlot {
  wire: number;
  state: WireSlot['state'];
  mark: { value: number; exact: boolean } | null;
}

export interface FrameStatus {
  failures: number;
  turn: number;
  active: number;
  marking: boolean;
  uses_left: number[];
  helper_used: boolean[];
  outcome: WireOutcome | null;
  /** The roll on offer (`value_die`) and the seat with the bomb (`bomb_in_hand`). */
  die?: { dice: [number, number]; value: number };
  bomb?: number;
  /** The seat of each stand, once stands have changed hands. */
  owners?: number[];
}

export type FrameEvent = { type: string } & Record<string, unknown>;

export interface Frame extends FrameStatus {
  actor: number;
  events: FrameEvent[];
  changes: (FrameSlot & { stand: number; slot: number })[];
}

export interface Frames {
  version: number;
  setup: {
    mission: string;
    players: number;
    failure_limit: number;
    wires: WireDef[];
    equipment: string[];
    helpers: string[];
    helper_of: number[];
    owners: number[];
    start: number;
  };
  initial: FrameStatus & { stands: FrameSlot[][] };
  steps: Frame[];
}

/** Texts of the cards, kept in the replay file so it opens the same way later. */
export interface ReplayInfo {
  mission: MissionInfo | null;
  equipment: EquipmentInfo[];
  helpers: HelperInfo[];
}

export interface Replay {
  format: typeof FORMAT;
  version: 1;
  game: 'wire-coop';
  run_id: string;
  seed: string;
  index: number;
  build_id: string;
  /** Profile labels by seat. */
  profiles: string[];
  frames: Frames;
  info: ReplayInfo;
}

const FORMAT = 'boardgame-studio-replay';

// ---- Reducer ----

export interface ReplayState {
  stands: FrameSlot[][];
  status: FrameStatus;
  /** Events of the steps applied so far. */
  log: WireLogEvent[];
  /** Per seat: has announced / has made its setup mark. */
  announced: boolean[];
  marked: boolean[];
  /** `stand:slot` places each seat has peeked at. */
  peeked: Set<string>[];
}

export function clampPosition(frames: Frames, k: number): number {
  return Number.isFinite(k) ? Math.min(frames.steps.length, Math.max(0, Math.trunc(k))) : 0;
}

/** A frame event (wire and card ids) as a log event (wire keys, card ids by name). */
export function logEvent(frames: Frames, ev: FrameEvent, n: number): WireLogEvent {
  const key = (id: unknown): string | null => (typeof id === 'number' ? (frames.setup.wires[id]?.key ?? null) : null);
  const out: Record<string, unknown> = { ...ev, n };
  if ('wire' in ev) out.wire = key(ev.wire);
  if (Array.isArray(ev.wires)) out.wires = ev.wires.map(key);
  // In a double guess `cut` is a wire id; in a double detector it is a place.
  if (typeof ev.cut === 'number') out.cut = key(ev.cut);
  if (typeof ev.card === 'number') out.equipment = frames.setup.equipment[ev.card] ?? String(ev.card);
  return out as unknown as WireLogEvent;
}

/** The table after the first `k` steps (0: the start). The frames are not changed. */
export function stateAt(frames: Frames, k: number): ReplayState {
  const { players } = frames.setup;
  const stands = frames.initial.stands.map((row) => [...row]);
  const log: WireLogEvent[] = [];
  const announced = Array<boolean>(players).fill(false);
  const marked = Array<boolean>(players).fill(false);
  const peeked = Array.from({ length: players }, () => new Set<string>());
  let status: FrameStatus = frames.initial;
  // Followed event by event: one step can swap stands twice.
  const owners = [...(frames.initial.owners ?? frames.setup.owners)];
  for (const step of frames.steps.slice(0, clampPosition(frames, k))) {
    for (const c of step.changes) stands[c.stand][c.slot] = { wire: c.wire, state: c.state, mark: c.mark };
    for (const ev of step.events) {
      const actor = ev.actor as number;
      if (ev.type === 'ability' && ev.target) peeked[actor]?.add(`${(ev.target as Spot).stand}:${(ev.target as Spot).slot}`);
      if (ev.type === 'crossed') {
        // What was peeked moves with the wire.
        const [x, y] = [ev.a as Spot, ev.b as Spot].map((p) => `${p.stand}:${p.slot}`);
        for (const set of peeked) {
          const [hadX, hadY] = [set.delete(x), set.delete(y)];
          if (hadX) set.add(y);
          if (hadY) set.add(x);
        }
      }
      if (ev.type === 'stand_swap') {
        // Whoever gave a stand away remembers its wires.
        const [a, b] = [ev.a as number, ev.b as number];
        for (const s of [a, b]) {
          stands[s].forEach((_, slot) => peeked[owners[s]]?.add(`${s}:${slot}`));
        }
        [owners[a], owners[b]] = [owners[b], owners[a]];
      }
      if (ev.type === 'announce') announced[actor] = true;
      if (ev.type === 'mark') marked[actor] = true;
      if (ev.type === 'peek') peeked[actor]?.add(`${(ev.target as Spot).stand}:${(ev.target as Spot).slot}`);
      if (ev.type === 'swap') {
        // The swapped stands are sorted again, so what was peeked there is no longer in place.
        for (const s of [(ev.a as Spot).stand, (ev.b as Spot).stand]) {
          for (const set of peeked) for (const p of set) if (p.startsWith(`${s}:`)) set.delete(p);
        }
      }
      log.push(logEvent(frames, ev, log.length));
    }
    status = step;
  }
  return { stands, status, log, announced, marked, peeked };
}

/** The view the table draws: what `seat` sees, or every wire with `showAll`. */
export function replayView(replay: Replay, k: number, showAll: boolean, seat = 0): WireView {
  const { frames, info } = replay;
  const { setup } = frames;
  const st = stateAt(frames, k);
  const key = (id: number) => setup.wires[id].key;
  const owners = st.status.owners ?? setup.owners;
  const helpers = setup.helpers.length
    ? setup.helper_of.map((h_, s) => {
        const id = setup.helpers[h_];
        const card = info.helpers.find((x) => x.id === id);
        const used = st.status.helper_used[s] ?? false;
        return {
          seat: s,
          id,
          name: card?.name ?? id,
          description: card?.description ?? '',
          effect: card?.effect ?? { type: 'double_detector' },
          uses: 1,
          uses_left: used ? 0 : 1,
          used,
        };
      })
    : [];
  return {
    player: seat,
    mission: setup.mission,
    turn: st.status.turn,
    active: st.status.outcome ? null : st.status.active,
    failures: st.status.failures,
    failure_limit: setup.failure_limit,
    outcome: st.status.outcome,
    toggles: { solo_cut: true, public_claims: true },
    rules: { hidden_tokens: false, sequence: [], turn_limit: null, communication: false, setup_marks: true, helpers: helpers.length > 0 },
    wires: setup.wires,
    equipment: setup.equipment.map((id, i) => {
      const card = info.equipment.find((x) => x.id === id);
      return {
        id,
        description: card?.description ?? '',
        uses: card?.uses ?? 1,
        uses_left: st.status.uses_left[i] ?? 0,
        effect: card?.effect ?? { type: id },
      };
    }),
    helpers,
    announced: st.announced,
    marking: st.status.marking,
    marked: st.marked,
    tokens_left: {},
    owners,
    stands: st.stands.map((row, stand) =>
      row.map((s, slot): WireSlot => {
        const visible =
          showAll ||
          owners[stand] === seat ||
          s.state === 'cut' ||
          (s.state === 'marked' && (s.mark?.exact ?? true)) ||
          st.peeked[seat].has(`${stand}:${slot}`);
        return {
          // The table draws another seat's marked wire face down; showing all turns it up.
          state: showAll && s.state === 'marked' && owners[stand] !== seat ? 'hidden' : s.state,
          wire: visible ? key(s.wire) : null,
          mark: s.mark ? { wire: key(s.mark.value), exact: s.mark.exact } : null,
        };
      }),
    ),
    log: st.log,
    log_len: st.log.length,
  };
}

/** Lab games are played by bots only. */
export const seatName = (seat: number): string => `Bot ${seat + 1}`;

function textCtx(view: WireView): TextCtx {
  return { me: -1, owners: view.owners, name: seatName, isBot: () => true, equipment: view.equipment };
}

/** One log line per step, in order. */
export function stepLines(replay: Replay): string[] {
  const last = replayView(replay, replay.frames.steps.length, true);
  const ctx = textCtx(last);
  let n = 0;
  return replay.frames.steps.map((step) => {
    const events = last.log.slice(n, (n += step.events.length));
    return events.length ? events.map((ev) => logText(ev, ctx)).join('; ') : `${seatName(step.actor)}: akcja`;
  });
}

// ---- The replay file ----

export function buildReplay(log: GameLog, profileLabel: (id: string) => string, info: ReplayInfo): Replay {
  return {
    format: FORMAT,
    version: 1,
    game: 'wire-coop',
    run_id: log.run_id,
    seed: String(log.seed),
    index: log.index,
    build_id: log.build_id,
    profiles: log.record.profiles.map(profileLabel),
    frames: log.record.frames as Frames,
    info,
  };
}

export const replayFileName = (r: Replay): string => `kable-${r.run_id}-${r.seed}.json`.replace(/[^\w.-]/g, '_');

/** Parses a saved replay; throws a Polish message when the file cannot be drawn. */
export function parseReplay(text: string): Replay {
  const bad = new Error('To nie jest poprawny plik powtórki.');
  let r: Replay;
  try {
    r = JSON.parse(text) as Replay;
  } catch {
    throw bad;
  }
  if (r?.format !== FORMAT || r.game !== 'wire-coop') throw bad;
  if (r.version !== 1 || r.frames?.version !== 1) throw new Error('Nieobsługiwana wersja pliku powtórki.');
  try {
    // Wire keys end up in SVG markup, so only the registry form is accepted.
    if (!r.frames.setup.wires.every((w) => /^[a-z_]+:\d+(\.\d+)?$/.test(w.key))) throw bad;
    if (!Array.isArray(r.profiles) || !Array.isArray(r.info.equipment) || !Array.isArray(r.info.helpers)) throw bad;
    // Every wire id must resolve, also in the middle of the game.
    const slots = [...r.frames.initial.stands.flat(), ...r.frames.steps.flatMap((x) => x.changes)];
    const known = (id: number) => id in r.frames.setup.wires;
    if (!slots.every((x) => known(x.wire) && (!x.mark || known(x.mark.value)))) throw bad;
    replayView(r, r.frames.steps.length, true);
    stepLines(r);
  } catch {
    throw bad;
  }
  return r;
}

/** The card texts of the current server (empty when they cannot be loaded). */
export async function loadReplayInfo(mission: string): Promise<ReplayInfo> {
  const options = await listGames()
    .then((games) => games.find((g) => g.id === 'wire-coop')?.options)
    .catch(() => undefined);
  return {
    mission: options?.missions?.find((m) => m.id === mission) ?? null,
    equipment: options?.equipment ?? [],
    helpers: options?.helpers ?? [],
  };
}

// ---- View ----

const SPEEDS = [
  { label: '0,5×', ms: 2400 },
  { label: '1×', ms: 1200 },
  { label: '2×', ms: 600 },
  { label: '4×', ms: 300 },
];

function download(replay: Replay): void {
  const url = URL.createObjectURL(new Blob([JSON.stringify(replay)], { type: 'application/json' }));
  const a = h('a', { href: url, download: replayFileName(replay) });
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** The replay screen. It redraws itself; `onClose` returns to the lab. */
export function replayScreen(replay: Replay, onClose: () => void): HTMLElement {
  const total = replay.frames.steps.length;
  const lines = stepLines(replay);
  let k = 0;
  let showAll = true;
  let speed = 1;
  let timer = 0;
  const ui = initialUi();

  const stop = () => {
    window.clearInterval(timer);
    timer = 0;
  };
  const go = (n: number) => {
    k = clampPosition(replay.frames, n);
    if (k === total) stop();
    draw();
  };
  const play = () => {
    stop();
    if (k === total) k = 0;
    timer = window.setInterval(() => (root.isConnected ? go(k + 1) : stop()), SPEEDS[speed].ms);
  };

  const btn = (label: string, title: string, onclick: () => void, disabled = false) =>
    h('button', { type: 'button', title, 'aria-label': title, disabled, onclick }, label);
  const playBtn = btn('▶', 'Odtwarzaj', () => {
    if (timer) stop();
    else play();
    draw();
  });
  const backBtn = btn('⏮', 'Krok wstecz', () => (stop(), go(k - 1)));
  const nextBtn = btn('⏭', 'Krok naprzód', () => (stop(), go(k + 1)));
  const slider = h('input', {
    type: 'range', min: 0, max: total, step: 1, 'aria-label': 'Krok',
    oninput: (e: Event) => (stop(), go(Number((e.target as HTMLInputElement).value))),
  }) as HTMLInputElement;
  const counter = h('span.lab-replay-count');
  const status = h('p.lab-replay-status');
  const tableBox = h('div.lab-replay-table');
  const list = h('ol.lab-replay-log', lines.map((line, i) => h('li', { onclick: () => (stop(), go(i + 1)) }, line)));

  // The die and the bomb after `k` steps, when the game has them.
  const moduleText = (k: number): string => {
    const s: FrameStatus = k === 0 ? replay.frames.initial : replay.frames.steps[k - 1];
    return `${s.die ? ` · kości: ${s.die.value}` : ''}${s.bomb === undefined ? '' : ` · bomba: ${seatName(s.bomb)}`}`;
  };

  const draw = () => {
    const view = replayView(replay, k, showAll);
    const ctx: WireTableCtx = {
      state: { type: 'state', step: k, view, legal: [], waiting: [], chosen: null },
      ui,
      text: textCtx(view),
      room: `replay:${replay.run_id}:${replay.seed}`,
      mission: replay.info.mission,
      spectator: true,
      setUi: () => draw(),
      act: () => {},
      playAgain: () => {},
      newGame: () => {},
    };
    tableBox.replaceChildren(tableView(ctx, { targets: new Set(), owns: new Set(), glowOwn: false, dim: new Set(), sel: new Set() }));
    playBtn.textContent = timer ? '⏸' : '▶';
    playBtn.title = timer ? 'Pauza' : 'Odtwarzaj';
    playBtn.setAttribute('aria-label', playBtn.title);
    (backBtn as HTMLButtonElement).disabled = k === 0;
    (nextBtn as HTMLButtonElement).disabled = k === total;
    slider.value = String(k);
    counter.textContent = `${k} / ${total}`;
    const o = view.outcome;
    status.textContent = o
      ? `${outcomeText(o).title} ${outcomeText(o).detail}`
      : `Porażki: ${view.failures}/${view.failure_limit} · ${k === 0 ? 'początek gry' : `kolej: ${seatName(view.active ?? 0)}`}${moduleText(k)}`;
    [...list.children].forEach((li, i) => li.classList.toggle('current', i === k - 1));
    // Keep the current line visible without scrolling the page.
    const current = list.children[Math.max(0, k - 1)] as HTMLElement | undefined;
    if (current) list.scrollTop = current.offsetTop - list.clientHeight / 2;
  };

  const defs = h('div.w-defs');
  defs.innerHTML = wireDefsSvg();
  const root = h(
    'main.table.wire.lab-replay',
    defs,
    h('div.lab-replay-head',
      h('b', `Powtórka: gra ${replay.index + 1}, ziarno ${replay.seed}`),
      btn('Zapisz do pliku', 'Zapisz powtórkę jako JSON', () => download(replay)),
      btn('Zamknij', 'Wróć do laboratorium', () => (stop(), onClose()))),
    h('p.lab-note', replay.profiles.map((p, i) => `${seatName(i)}: ${p}`).join(' · ')),
    status,
    h('div.lab-replay-controls',
      backBtn, playBtn, nextBtn, slider, counter,
      h('label', 'Tempo ', h('select', {
        onchange: (e: Event) => {
          speed = Number((e.target as HTMLSelectElement).value);
          if (timer) play();
        },
      }, SPEEDS.map((s, i) => h('option', { value: String(i), selected: i === speed }, s.label)))),
      h('label', h('input', {
        type: 'checkbox', checked: showAll,
        onchange: (e: Event) => ((showAll = (e.target as HTMLInputElement).checked), draw()),
      }), ' Pokaż zakryte kable')),
    tableBox,
    list,
  );
  tbl.zoomed = null;
  tbl.card = null;
  draw();
  return root;
}
