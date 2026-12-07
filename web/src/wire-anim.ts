// All animation code of the wire-coop table lives here.
//
// The table is redrawn from scratch on every state, so nothing is tweened
// between two DOM trees. Instead every wire, token, seat and card has a stable
// element id (see the `*Id` helpers) and this module compares the previous view
// with the new one, then puts `anim-*` classes on the elements that changed.
// The CSS keyframes for those classes are in wire.css (section "Animations").
// Later moves can be animated the same way: a token flying from the pool to a
// wire, a wire being cut, a card being used. Each such move already has its
// two end points (`poolTokenId` and `wireId`), only the keyframes are missing.

import type { Spot, WireLogEvent, WireView } from './types';
import { buildTrack, trackTokenId } from './wire-track';

// ---- Stable element ids ----

const slug = (s: string): string => s.replace(/[^A-Za-z0-9]+/g, '-');

/** A wire of a stand: `w-<stand>-<slot>`. */
export const wireId = (stand: number, slot: number): string => `w-${stand}-${slot}`;
export const standId = (stand: number): string => `stand-${stand}`;
export const seatId = (seat: number): string => `seat-${seat}`;
/** One info token in the pool: `tok-number-5-1` is the second token of value 5. */
export const poolTokenId = (key: string, index: number): string => `tok-${slug(key)}-${index}`;
/** The pool slot of one value (a chip with its tokens). */
export const poolItemId = (key: string): string => `pool-${slug(key)}`;
export const helperId = (seat: number): string => `helper-${seat}`;
export const equipmentId = (id: string): string => `eq-${slug(id)}`;
export const POOL_ID = 'w-pool';
export const FAILURES_ID = 'w-failures';

// ---- What changed between two views ----

export type AnimKind =
  /** A wire was cut. */
  | 'cut'
  /** An info token was put on a wire. */
  | 'mark'
  /** A wire that was pointed at (guess, detector, equipment). */
  | 'point'
  /** An own wire that was named. */
  | 'own'
  /** A token left the pool. */
  | 'token'
  /** The failure counter went up. */
  | 'fail'
  /** A helper or an equipment card was used. */
  | 'card'
  /** A green token was placed under or on a number of the progress track. */
  | 'place'
  /** A card turned over (a helper that was used). */
  | 'flip'
  /** An equipment card was unlocked. */
  | 'unlock';

export interface AnimEvent {
  kind: AnimKind;
  /** Element id the class goes on (see the id helpers above). */
  id: string;
}

/** What is remembered of the last view drawn. */
export interface Snapshot {
  /** Which game the view belongs to (the room code): another game starts without animations. */
  key: string;
  /** `stand:slot` -> state. */
  slots: Record<string, string>;
  tokens: Record<string, number>;
  failures: number;
  usedHelpers: number[];
  /** Equipment id -> uses left. */
  uses: Record<string, number>;
  /** Track item key -> where its green token lies (`none`, `under`, `on`). */
  track: Record<string, string>;
  /** Equipment ids that were unlocked. */
  unlocked: string[];
  /** Highest log number seen. */
  lastN: number;
  logLen: number;
}

export function snapshot(v: WireView, key = ''): Snapshot {
  const slots: Record<string, string> = {};
  v.stands.forEach((row, stand) => row.forEach((s, slot) => (slots[`${stand}:${slot}`] = s.state)));
  return {
    key,
    slots,
    tokens: { ...v.tokens_left },
    failures: v.failures,
    usedHelpers: v.helpers.filter((hp) => hp.used).map((hp) => hp.seat),
    uses: Object.fromEntries(v.equipment.map((e) => [e.id, e.uses_left])),
    track: Object.fromEntries(buildTrack(v).map((i) => [i.key, i.token])),
    unlocked: v.equipment.filter((e) => e.unlocked !== false).map((e) => e.id),
    lastN: v.log.reduce((m, e) => Math.max(m, e.n), -1),
    logLen: v.log_len,
  };
}

const present = (spots: (Spot | null)[]): Spot[] => spots.filter((s): s is Spot => s !== null);

/** The wires an event pointed at and the own wires it named (those the viewer may see). */
function spotsOf(ev: WireLogEvent): { point: Spot[]; own: Spot[] } {
  switch (ev.type) {
    case 'mark':
    case 'announce':
    case 'free_token':
      return { point: [], own: [ev.own] };
    // `own` is null for a miss seen by another seat: nothing to show there.
    case 'guess':
      return { point: [ev.target], own: present([ev.own]) };
    case 'double_guess':
      return { point: [ev.target], own: present(ev.own) };
    case 'double_detector':
      return { point: [ev.a, ev.b], own: present([ev.own]) };
    case 'parity':
    case 'peek':
    case 'declare':
    case 'mine':
      return { point: [ev.target], own: [] };
    case 'compare':
    case 'swap':
    case 'crossed':
      return { point: [ev.a, ev.b], own: [] };
    case 'ability':
      return { point: present([ev.target]), own: [] };
    default:
      return { point: [], own: [] };
  }
}

/**
 * The animations that bring the table from `prev` to the new view. Nothing
 * for the first view and for a different game (another `key`, or the log got shorter).
 */
export function diffViews(prev: Snapshot | null, next: WireView, key = ''): AnimEvent[] {
  if (!prev || prev.key !== key || next.log_len < prev.logLen) return [];
  const out: AnimEvent[] = [];
  const now = snapshot(next);

  for (const [k, state] of Object.entries(now.slots)) {
    const [stand, slot] = k.split(':').map(Number);
    const before = prev.slots[k];
    if (before === state || before === undefined) continue;
    if (state === 'cut') out.push({ kind: 'cut', id: wireId(stand, slot) });
    else if (state === 'marked') out.push({ kind: 'mark', id: wireId(stand, slot) });
  }

  for (const ev of next.log) {
    if (ev.n <= prev.lastN) continue;
    const { point, own } = spotsOf(ev);
    for (const s of point) out.push({ kind: 'point', id: wireId(s.stand, s.slot) });
    for (const s of own) out.push({ kind: 'own', id: wireId(s.stand, s.slot) });
  }

  // The token that left the pool is the last one still lying there before.
  for (const [key, left] of Object.entries(now.tokens)) {
    const was = prev.tokens[key];
    if (was !== undefined && left < was) {
      for (let i = left; i < was; i++) out.push({ kind: 'token', id: poolTokenId(key, i) });
    }
  }

  if (now.failures > prev.failures) out.push({ kind: 'fail', id: FAILURES_ID });
  for (const seat of now.usedHelpers) {
    if (prev.usedHelpers.includes(seat)) continue;
    out.push({ kind: 'card', id: helperId(seat) });
    out.push({ kind: 'flip', id: helperId(seat) });
  }
  for (const [key, token] of Object.entries(now.track)) {
    if (token !== 'none' && prev.track[key] !== undefined && prev.track[key] !== token) out.push({ kind: 'place', id: trackTokenId(key) });
  }
  for (const id of now.unlocked) if (!prev.unlocked.includes(id) && prev.uses[id] !== undefined) out.push({ kind: 'unlock', id: equipmentId(id) });
  for (const [id, left] of Object.entries(now.uses)) {
    if (prev.uses[id] !== undefined && left < prev.uses[id]) out.push({ kind: 'card', id: equipmentId(id) });
  }
  return out;
}

// ---- Applying them to the DOM ----

/** Puts the `anim-<kind>` classes on the elements of a freshly drawn table (ids are plain `[A-Za-z0-9-]`). */
export function playAnimations(root: ParentNode, events: AnimEvent[]): void {
  for (const e of events) {
    const el = root.querySelector(`#${e.id}`);
    el?.classList.add(`anim-${e.kind}`);
  }
}

let last: Snapshot | null = null;

/** Call once per drawn table: animates what changed since the previous call. `key` names the game (room code). */
export function animate(root: ParentNode, view: WireView, key = ''): void {
  playAnimations(root, diffViews(last, view, key));
  last = snapshot(view, key);
}

/** Forgets the previous view (a new room starts without animations). */
export function resetAnimations(): void {
  last = null;
}
