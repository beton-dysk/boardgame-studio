// The play-by-play feed of the wire-coop table: a small box at the top centre
// that slides in for every move (a bot's or a human's), stays a moment and
// slides out again. Moves that arrive while one is showing wait in a queue, so
// nothing is skipped.
//
// The table is redrawn from scratch on every state (see wire-anim.ts), so the
// feed keeps its memory, its queue and its DOM host outside the redrawn tree:
// the host element hangs on `document.body` and is never replaced.
//
// Everything that decides what is said and when (`feedItems`, `feedText`,
// `holdMs`) is pure and tested in wire-feed.test.ts; `updateFeed` and
// `hideFeed` at the bottom are the thin DOM part.

import { h } from './dom';
import type { WireLogEvent, WireView } from './types';
import { outcomeText, parityWhat, spotText, wireText, type TextCtx, ABILITY_TEXT } from './wire';

export type FeedTone = 'info' | 'good' | 'bad' | 'save';

export interface FeedItem {
  /** Unique within a game: the log number, or `fail-<n>` / `end`. */
  id: string;
  text: string;
  tone: FeedTone;
}

// ---- Texts (Polish, short) ----

/** Mid-sentence form of a place: `Twój 3. kabel` becomes `twój 3. kabel`. */
const lowerFirst = (s: string): string => s.charAt(0).toLowerCase() + s.slice(1);

/** Who acted: `Ty` for me, else the seat's name (`Bot 3`, `Ania`). */
function who(ctx: TextCtx, seat: number): string {
  return seat === ctx.me ? 'Ty' : ctx.name(seat);
}

const place = (ctx: TextCtx, s: Parameters<typeof spotText>[1]): string => lowerFirst(spotText(ctx, s));

/** `przecięto` for a hit, `pudło` for a miss; a miss without a token is said so. */
function verdict(hit: boolean, noToken: boolean, cut?: string): string {
  if (hit) return cut ? `trafione – przecięto ${cut}` : 'trafione – kable przecięte';
  return noToken ? 'pudło (bez żetonu)' : 'pudło';
}

/** One move in a short sentence. Never needs where the actor holds a named wire. */
export function feedText(ev: WireLogEvent, ctx: TextCtx): { text: string; tone: FeedTone } {
  const info = (text: string) => ({ text, tone: 'info' as const });
  switch (ev.type) {
    case 'mark':
      return info(`${who(ctx, ev.actor)}: żeton ${wireText(ev.wire)} na swoim kablu`);
    case 'guess': {
      const ask = ev.wire
        ? `czy ${place(ctx, ev.target)} to ${wireText(ev.wire)}?`
        : `wskazuje ${place(ctx, ev.target)}`;
      return {
        text: `${who(ctx, ev.actor)}: ${ask} – ${verdict(ev.hit, ev.no_token, ev.wire ? wireText(ev.wire) : undefined)}`,
        tone: ev.hit ? 'good' : 'bad',
      };
    }
    case 'solo_cut':
      return { text: `${who(ctx, ev.actor)}: przecina swoje kable ${wireText(ev.wire)} (${ev.count})`, tone: 'good' };
    case 'double_guess': {
      const ask = ev.wires
        ? `czy ${place(ctx, ev.target)} to ${wireText(ev.wires[0])} lub ${wireText(ev.wires[1])}?`
        : `wskazuje podwójnie ${place(ctx, ev.target)}`;
      return {
        text: `${who(ctx, ev.actor)}: ${ask} – ${verdict(ev.hit, ev.no_token, ev.cut ? wireText(ev.cut) : undefined)}`,
        tone: ev.hit ? 'good' : 'bad',
      };
    }
    case 'double_detector': {
      const ask = ev.wire
        ? `wykrywacz: czy ${place(ctx, ev.a)} lub ${place(ctx, ev.b)} to ${wireText(ev.wire)}?`
        : `wykrywacz: ${place(ctx, ev.a)} i ${place(ctx, ev.b)}`;
      return {
        text: `${who(ctx, ev.actor)}: ${ask} – ${verdict(ev.hit, ev.no_token, ev.cut ? place(ctx, ev.cut) : undefined)}`,
        tone: ev.hit ? 'good' : 'bad',
      };
    }
    case 'announce':
      return info(`${who(ctx, ev.actor)}: ogłasza swój kabel ${wireText(ev.wire)}`);
    case 'parity':
      return info(`${who(ctx, ev.actor)}: test parzystości – ${place(ctx, ev.target)} ${parityWhat(ev)}`);
    case 'compare': {
      const rel = ev.or_equal ? 'nie jest większy niż' : 'jest mniejszy niż';
      return info(`${who(ctx, ev.actor)}: ${place(ctx, ev.a)} ${rel} ${place(ctx, ev.b)}? – ${ev.holds ? 'tak' : 'nie'}`);
    }
    case 'peek':
      return info(`${who(ctx, ev.actor)}: zerka na ${place(ctx, ev.target)}`);
    case 'swap':
      return info(`${who(ctx, ev.actor)}: zamienia ${place(ctx, ev.a)} z ${place(ctx, ev.b)}`);
    case 'absorb':
      return { text: 'Bezpiecznik uratował drużynę przed porażką!', tone: 'save' };
    case 'declare':
      return {
        text: `${who(ctx, ev.actor)}: czy ${place(ctx, ev.target)} jest niebezpieczny? – ${verdict(ev.hit, ev.no_token)}`,
        tone: ev.hit ? 'good' : 'bad',
      };
    case 'mine':
      return { text: `${who(ctx, ev.actor)}: ${place(ctx, ev.target)} był zaminowany (${wireText(ev.wire)})!`, tone: 'bad' };
    case 'roll':
      return info(`Kości: do przecięcia ${ev.value}`);
    case 'pass':
      return info(`${who(ctx, ev.actor)}: pas`);
    case 'no_taker':
      return { text: `Nikt nie bierze ${ev.value} – porażka`, tone: 'bad' };
    case 'bet':
      return info(`${who(ctx, ev.actor)}: podwaja stawkę`);
    case 'free_guess':
      return info(`${who(ctx, ev.actor)}: darmowy strzał`);
    case 'free_token':
      return info(`${who(ctx, ev.actor)}: darmowy żeton ${wireText(ev.wire)}`);
    case 'fuse':
      return { text: 'Lont: runda bez cięcia – porażka', tone: 'bad' };
    case 'ability':
      return info(`Zdarzenie: ${ABILITY_TEXT[ev.ability]}`);
    case 'crossed':
      return info(`Zamiana: ${place(ctx, ev.a)} z ${place(ctx, ev.b)}`);
    case 'stand_swap':
      return info(`Zamiana stojaków ${ev.a + 1} i ${ev.b + 1}`);
  }
}

// ---- What is new since the last view ----

/** What is remembered of the last view the feed saw. */
export interface FeedMemory {
  /** The game (room code): another game starts with a fresh memory. */
  key: string;
  /** Highest log number announced. */
  lastN: number;
  logLen: number;
  failures: number;
  over: boolean;
}

export function feedMemory(v: WireView, key: string): FeedMemory {
  return {
    key,
    lastN: v.log.reduce((m, e) => Math.max(m, e.n), -1),
    logLen: v.log_len,
    failures: v.failures,
    over: v.outcome !== null,
  };
}

/**
 * The announcements for what happened between `prev` and `view`: one per new
 * log entry, then the failure counter when it went up, then the end of the
 * mission. The first view of a game (or a shorter log: a new game) only sets
 * the memory, so a rejoin does not replay the old log.
 */
export function feedItems(
  prev: FeedMemory | null,
  view: WireView,
  ctx: TextCtx,
  key: string,
): { memory: FeedMemory; items: FeedItem[] } {
  const memory = feedMemory(view, key);
  if (!prev || prev.key !== key || view.log_len < prev.logLen) return { memory, items: [] };
  const items: FeedItem[] = [];
  for (const ev of view.log) {
    if (ev.n <= prev.lastN) continue;
    items.push({ id: String(ev.n), ...feedText(ev, ctx) });
  }
  if (view.failures > prev.failures) {
    items.push({
      id: `fail-${view.failures}`,
      text: `Porażki: ${view.failures}/${view.failure_limit}`,
      tone: 'bad',
    });
  }
  if (view.outcome && !prev.over) {
    const t = outcomeText(view.outcome);
    items.push({ id: 'end', text: `${t.title} ${t.detail}`.trim(), tone: view.outcome.result === 'won' ? 'good' : 'bad' });
  }
  return { memory, items };
}

// ---- Timing ----

/** How long a box stays fully shown, and how long it takes to slide in or out. */
export const SHOW_MS = 2500;
export const SLIDE_MS = 350;
/** The shortest stay when many announcements are waiting. */
export const MIN_SHOW_MS = 1200;

/**
 * How long the next box stays. It is `SHOW_MS`, shortened (never skipped) once
 * more than two announcements wait, so the feed does not fall far behind.
 */
export function holdMs(waiting: number): number {
  if (waiting <= 2) return SHOW_MS;
  return Math.max(MIN_SHOW_MS, SHOW_MS - (waiting - 2) * 400);
}

// ---- DOM (outside the redrawn table) ----

const queue: FeedItem[] = [];
let memory: FeedMemory | null = null;
let host: HTMLElement | null = null;
let showing: { el: HTMLElement; timers: number[] } | null = null;

function hostEl(): HTMLElement {
  if (!host) host = h('div.w-feed', { id: 'w-feed', role: 'status', 'aria-live': 'polite' });
  if (!host.isConnected) document.body.append(host);
  return host;
}

function pump(): void {
  if (showing || !queue.length) return;
  const item = queue.shift() as FeedItem;
  const hold = holdMs(queue.length);
  const el = h(`div.w-feed-item.${item.tone}`, item.text);
  hostEl().append(el);
  const timers: number[] = [];
  const entry = { el, timers };
  showing = entry;
  // Two frames: the box starts off screen, then the `in` class slides it down.
  timers.push(window.setTimeout(() => el.classList.add('in'), 20));
  timers.push(window.setTimeout(() => el.classList.add('out'), 20 + SLIDE_MS + hold));
  timers.push(
    window.setTimeout(() => {
      el.remove();
      showing = null;
      pump();
    }, 20 + SLIDE_MS + hold + SLIDE_MS),
  );
}

/** Call once per drawn table: queues what the last state added and shows it. */
export function updateFeed(view: WireView, ctx: TextCtx, key: string): void {
  if (memory && memory.key !== key) clearFeed();
  const r = feedItems(memory, view, ctx, key);
  memory = r.memory;
  queue.push(...r.items);
  hostEl();
  pump();
}

function clearFeed(): void {
  queue.length = 0;
  if (showing) {
    for (const t of showing.timers) window.clearTimeout(t);
    showing.el.remove();
    showing = null;
  }
}

/** Forgets everything (the table is gone: lobby, another game). */
export function hideFeed(): void {
  clearFeed();
  memory = null;
  host?.remove();
}
