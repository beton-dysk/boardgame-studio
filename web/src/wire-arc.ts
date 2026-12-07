// Geometry of the wire-coop table seen from my seat: I sit at the bottom, the
// stands of all the other players sit on an arc at the top. Together they span
// at most 60 degrees of that arc, every stand is turned a little towards me, and
// the two stands of a player holding two lie next to each other. Pure numbers,
// so it is covered by vitest; wire-table.ts turns them into CSS variables.

import type { StandModel } from './wire';

/** All the opponents' stands together never span more than this (degrees). */
export const MAX_ARC_SPAN = 60;
/** Angle between two neighbouring stands (degrees); fewer stands span less than the maximum. */
export const ARC_STEP = 20;
/** How far the outermost stands drop towards me, as a fraction of the arc height. */
export const ARC_DROP = 0.3;

export interface ArcPos {
  /** Position on the arc, 0 = leftmost as seen from my seat. */
  index: number;
  /** Degrees from straight ahead; negative = to my left. */
  angle: number;
  /** Rotation of the stand in degrees (clockwise positive): its bottom edge faces me. */
  rotate: number;
  /** 0 for the stand straight ahead (the farthest from me), 1 for the outermost ones. */
  drop: number;
}

/** The angle the `n` stands span together (0 for one stand). */
export function arcSpan(n: number, step = ARC_STEP, max = MAX_ARC_SPAN): number {
  return n <= 1 ? 0 : Math.min(max, (n - 1) * step);
}

/** Positions of `n` stands on the arc, left to right as seen from my seat. */
export function arcPositions(n: number, step = ARC_STEP, max = MAX_ARC_SPAN): ArcPos[] {
  const span = arcSpan(n, step, max);
  const half = span / 2;
  const edge = half > 0 ? 1 - Math.cos((half * Math.PI) / 180) : 1;
  return Array.from({ length: Math.max(0, n) }, (_, index) => {
    const angle = n <= 1 ? 0 : -half + (index * span) / (n - 1);
    const rad = (angle * Math.PI) / 180;
    return {
      index,
      angle: round(angle),
      rotate: round(angle),
      drop: edge > 0 ? round((1 - Math.cos(rad)) / edge) : 0,
    };
  });
}

const round = (x: number): number => Math.round(x * 100) / 100;

/**
 * How far the corner of the most turned stand swings up or down from where it
 * would be unturned, as a multiple of the stand's width: `sin(angle) / 2` of the
 * outermost stand (a stand turns around the middle of its bottom edge, so each
 * half of it swings by half its width times the sine). wire.css multiplies it by
 * the stand's width to leave exactly that much room above and below the arc.
 */
export function arcSwing(positions: ArcPos[]): number {
  const angle = positions.reduce((m, p) => Math.max(m, Math.abs(p.rotate)), 0);
  return Math.round((Math.sin((angle * Math.PI) / 180) / 2) * 1000) / 1000;
}

/**
 * The other players' stands in arc order: clockwise from my seat, so the seat
 * after mine is on the left; the stands of one seat stay next to each other.
 */
export function arcOrder(stands: StandModel[], me: number, seats: number): StandModel[] {
  const rank = (s: StandModel) => (s.seat - me + seats) % seats;
  return stands.filter((s) => s.seat !== me).sort((a, b) => rank(a) - rank(b) || a.stand - b.stand);
}

/** My own stands, in stand order. */
export function myStands(stands: StandModel[], me: number): StandModel[] {
  return stands.filter((s) => s.seat === me).sort((a, b) => a.stand - b.stand);
}

/**
 * How many wires per stand fit across a width, for the phone layout: the arc
 * compresses (smaller stands) instead of wrapping. Returns the width of one
 * wire cell in px, between `min` and `max`.
 */
export function wireCellWidth(width: number, wires: number, stands: number, min = 8, max = 30): number {
  if (wires <= 0 || stands <= 0) return max;
  const gaps = (stands + 1) * 6;
  return Math.max(min, Math.min(max, Math.floor((width - gaps) / wires)));
}
