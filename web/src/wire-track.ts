// The middle of the Kable table: the cut-progress track (numbers 1-12 in a row
// with the special wires of the mission between them at their sort positions,
// a green token UNDER a number once two wires of that value are cut and ON it
// once all of them are cut) and the failure counter drawn as a burning fuse.
// The model is pure data and the drawings are plain SVG strings, so both are
// covered by vitest.

import type { WireTrack, WireView } from './types';

export type TrackToken = 'none' | 'under' | 'on';

export interface TrackItem {
  /** Wire key: `number:5`, `hazard:3.5`, `neutral:6.25`. */
  key: string;
  special: boolean;
  kind: 'number' | 'hazard' | 'neutral';
  /** Sort position: the number, or e.g. 3.5 between the 3 and the 4. */
  pos: number;
  /** Text on the plaque: `5` or `3.5`. */
  label: string;
  total: number;
  cut: number;
  /** Uncut copies that are face up with a token (specials only). */
  revealed: number;
  /** At least one wire of this value is in the game. */
  inPlay: boolean;
  token: TrackToken;
  /** Cutting it ends the game (a hazard). */
  ends: boolean;
}

/** Where the green token lies: nothing before two cuts, under the number after two, on it when all are cut. */
export function trackToken(total: number, cut: number): TrackToken {
  if (total > 0 && cut >= total) return 'on';
  return cut >= 2 ? 'under' : 'none';
}


/** The track from the stands, for a server that does not send `view.track`. */
export function trackFromView(view: WireView): WireTrack {
  const cutOf = new Map<string, number>();
  view.stands.forEach((row) =>
    row.forEach((s) => {
      if (s.state === 'cut' && s.wire) cutOf.set(s.wire, (cutOf.get(s.wire) ?? 0) + 1);
    }),
  );
  const numbers: WireTrack['numbers'] = [];
  const hi = Math.max(12, ...view.wires.filter((w) => w.kind === 'number').map((w) => w.value ?? 0));
  for (let value = 1; value <= hi; value++) {
    const def = view.wires.find((w) => w.key === `number:${value}`);
    numbers.push({ value, total: def?.copies ?? 0, cut: cutOf.get(`number:${value}`) ?? 0 });
  }
  const specials: WireTrack['specials'] = view.wires
    .filter((w) => w.kind !== 'number')
    .map((w) => ({
      wire: w.key,
      kind: w.kind,
      pos: Number(w.key.slice(w.key.indexOf(':') + 1)),
      total: w.copies,
      cut: cutOf.get(w.key) ?? 0,
      revealed: 0,
      ends_game_on_cut: w.ends_game_on_cut,
    }));
  return { numbers, specials };
}

/** The items of the track in order: numbers with the special wires between them. */
export function buildTrack(view: WireView): TrackItem[] {
  const t = view.track ?? trackFromView(view);
  const items: TrackItem[] = [
    ...t.numbers.map(
      (n): TrackItem => ({
        key: `number:${n.value}`,
        special: false,
        kind: 'number',
        pos: n.value,
        label: String(n.value),
        total: n.total,
        cut: n.cut,
        revealed: 0,
        inPlay: n.total > 0,
        token: trackToken(n.total, n.cut),
        ends: false,
      }),
    ),
    ...t.specials.map(
      (s): TrackItem => ({
        key: s.wire,
        special: true,
        kind: s.kind === 'hazard' ? 'hazard' : 'neutral',
        pos: s.pos,
        label: String(s.pos),
        total: s.total,
        cut: s.cut,
        revealed: s.revealed,
        inPlay: s.total > 0,
        token: trackToken(s.total, s.cut),
        ends: s.ends_game_on_cut,
      }),
    ),
  ];
  // Specials sit between the numbers; a special at a number's own position goes after it.
  return items.sort((a, b) => a.pos - b.pos || Number(a.special) - Number(b.special));
}

/** Wires cut and wires in the game, over the whole track. */
export function trackTotals(items: TrackItem[]): { cut: number; total: number } {
  return items.reduce((s, i) => ({ cut: s.cut + i.cut, total: s.total + i.total }), { cut: 0, total: 0 });
}

/** The numbers 1-12 whose wires are all cut. */
export function doneNumbers(items: TrackItem[]): number[] {
  return items.filter((i) => !i.special && i.token === 'on').map((i) => i.pos);
}

// ---- Layout and drawing of the track ----

export const NUM_W = 38;
export const SPECIAL_W = 30;
export const TRACK_H = 112;

export interface TrackSlot {
  x: number;
  w: number;
}

/** Horizontal slots of the items; their sum is the width of the drawing. */
export function trackLayout(items: TrackItem[]): { slots: TrackSlot[]; width: number } {
  let x = 0;
  const slots = items.map((i) => {
    const w = i.special ? SPECIAL_W : NUM_W;
    const s = { x, w };
    x += w;
    return s;
  });
  return { slots, width: x };
}

const slug = (s: string): string => s.replace(/[^A-Za-z0-9]+/g, '-');
/** Stable element id of a track item and of its green token (for wire-anim.ts). */
export const trackItemId = (key: string): string => `trk-${slug(key)}`;
export const trackTokenId = (key: string): string => `trk-tok-${slug(key)}`;

/** The green progress token (shared with the card templates in wire-cards.ts). */
export function greenTokenShapes(cx: number, cy: number, r: number): string {
  return (
    `<circle cx="${cx}" cy="${cy + 1.5}" r="${r}" fill="#0b2a14" opacity=".35"/>` +
    `<circle cx="${cx}" cy="${cy}" r="${r}" fill="url(#wc-green)" stroke="#1d6b36" stroke-width="1.6"/>` +
    `<circle cx="${cx}" cy="${cy}" r="${r - 3.2}" fill="none" stroke="#d9f5de" stroke-width="1" stroke-dasharray="2.4 2" opacity=".85"/>` +
    `<path d="M${cx - r * 0.38} ${cy + 0.5} l${r * 0.26} ${r * 0.3} l${r * 0.52} -${r * 0.62}" fill="none" stroke="#fff" stroke-width="${Math.max(1.6, r * 0.2)}" stroke-linecap="round" stroke-linejoin="round"/>`
  );
}

function plaque(i: TrackItem, x: number, w: number): string {
  const cx = x + w / 2;
  const faded = i.inPlay ? '' : ' opacity=".3"';
  if (!i.special) {
    const done = i.token === 'on';
    return (
      `<g${faded}>` +
      `<rect x="${cx - 15}" y="32" width="30" height="36" rx="8" fill="${done ? '#2d5a3d' : '#2b2a35'}" stroke="${done ? '#7fe29a' : '#6f6a80'}" stroke-width="1.6"/>` +
      `<text x="${cx}" y="57" text-anchor="middle" font-size="${i.label.length > 1 ? 18 : 21}" font-weight="800" fill="#f4efe2">${i.label}</text>` +
      `</g>`
    );
  }
  const hz = i.kind === 'hazard';
  const shape = hz
    ? `<path d="M${cx} 24 L${cx + 14} 52 H${cx - 14} Z" fill="url(#wc-haz)" stroke="#f5c400" stroke-width="1.8" stroke-linejoin="round"/>`
    : `<circle cx="${cx}" cy="40" r="13" fill="url(#wc-neu)" stroke="#aab1ba" stroke-width="1.8"/>`;
  return (
    `<g${faded}>` +
    shape +
    `<rect x="${cx - 13}" y="56" width="26" height="14" rx="5" fill="#1b1a22" stroke="${hz ? '#f5c400' : '#aab1ba'}" stroke-width="1"/>` +
    `<text x="${cx}" y="66.5" text-anchor="middle" font-size="10" font-weight="800" fill="#f4efe2">${i.label}</text>` +
    `</g>`
  );
}

function pips(i: TrackItem, x: number, w: number): string {
  if (!i.inPlay) return '';
  const n = Math.min(i.total, 6);
  const gap = 6;
  const x0 = x + w / 2 - ((n - 1) * gap) / 2;
  let out = '';
  for (let k = 0; k < n; k++) {
    const on = k < i.cut;
    out += `<circle cx="${x0 + k * gap}" cy="15" r="2.3" fill="${on ? '#7fe29a' : 'none'}" stroke="${on ? '#7fe29a' : '#8f8aa3'}" stroke-width="1"/>`;
  }
  return out;
}

/** The track as one `<svg>`: scales to any width, so a phone just gets a smaller drawing. */
export function trackSvg(items: TrackItem[]): string {
  const { slots, width } = trackLayout(items);
  let body = '';
  items.forEach((i, n) => {
    const { x, w } = slots[n];
    const cx = x + w / 2;
    let token = '';
    if (i.token === 'under') token = greenTokenShapes(cx, 94, 11);
    if (i.token === 'on') token = greenTokenShapes(cx, 50, 15);
    body +=
      `<g id="${trackItemId(i.key)}" class="trk-item${i.special ? ' special' : ''}${i.inPlay ? '' : ' off'}${i.token !== 'none' ? ` tok-${i.token}` : ''}" ` +
      `data-wire="${i.key}" data-cut="${i.cut}" data-total="${i.total}" data-token="${i.token}">` +
      `<title>${i.special ? (i.kind === 'hazard' ? '!' : '○') + ' ' : ''}${i.label}: ${i.cut}/${i.total}</title>` +
      pips(i, x, w) +
      plaque(i, x, w) +
      (token ? `<g id="${trackTokenId(i.key)}" class="trk-token ${i.token}">${token}</g>` : '') +
      `</g>`;
  });
  // The rail the plaques sit on.
  const rail = `<path d="M2 50 H${width - 2}" stroke="#4a4660" stroke-width="3" stroke-linecap="round" opacity=".6"/>`;
  return (
    `<svg class="trk-svg" viewBox="0 0 ${width} ${TRACK_H}" role="img" aria-label="Postęp cięcia" focusable="false">` +
    rail +
    body +
    '</svg>'
  );
}

// ---- The failure counter: a fuse ----

export interface FuseModel {
  failures: number;
  limit: number;
  /** Segments burnt so far (at most `limit`). */
  burnt: number;
  /** The detonator went off. */
  blown: boolean;
}

export function fuseModel(failures: number, limit: number): FuseModel {
  const l = Math.max(1, limit);
  const f = Math.max(0, failures);
  return { failures: f, limit: l, burnt: Math.min(f, l), blown: f >= l };
}

export const FUSE_W = 230;
export const FUSE_H = 64;

/** A cord of `limit` segments burning from the left towards a detonator on the right. */
export function fuseSvg(failures: number, limit: number): string {
  const m = fuseModel(failures, limit);
  const x0 = 26;
  const x1 = 176;
  const seg = (x1 - x0) / m.limit;
  let cord = '';
  for (let i = 0; i < m.limit; i++) {
    const x = x0 + i * seg;
    const burnt = i < m.burnt;
    cord +=
      `<rect class="fz-seg ${burnt ? 'burnt' : 'live'}" x="${x + 1}" y="26" width="${seg - 2}" height="10" rx="5" fill="${burnt ? '#2a2420' : '#d8b57a'}" stroke="${burnt ? '#58483a' : '#8a5a21'}" stroke-width="1"/>` +
      (burnt
        ? `<path d="M${x + 4} 31 h${seg - 8}" stroke="#ff7b3a" stroke-width="1" opacity=".55" stroke-dasharray="2 3"/>`
        : `<path d="M${x + 5} 27 l3 8 M${x + seg / 2} 27 l3 8" stroke="#8a5a21" stroke-width="1" opacity=".7"/>`);
  }
  // The burning end: a spark between the burnt and the live part.
  const sx = x0 + m.burnt * seg;
  const spark = m.blown
    ? ''
    : `<g class="fz-spark" transform="translate(${sx} 31)"><path d="M0 -11 L3 -3 L11 0 L3 3 L0 11 L-3 3 L-11 0 L-3 -3 Z" fill="#ffd34d" stroke="#ff7b3a" stroke-width="1.4"/><circle r="3" fill="#fff"/></g>`;
  const box = m.blown
    ? '<g class="fz-box blown"><rect x="184" y="14" width="34" height="34" rx="8" fill="#c8352b" stroke="#ffd34d" stroke-width="2.4"/><path d="M201 18 L206 30 L196 30 L203 46" fill="none" stroke="#fff" stroke-width="3" stroke-linejoin="round"/><path d="M178 8 L186 14 M224 6 L218 14 M226 34 L218 34 M178 54 L186 48" stroke="#ffd34d" stroke-width="2.4" stroke-linecap="round"/></g>'
    : '<g class="fz-box"><rect x="184" y="14" width="34" height="34" rx="8" fill="#3b3750" stroke="#8f8aa3" stroke-width="2"/><path d="M201 20 L205 31 L197 31 L202 42" fill="none" stroke="#f5c400" stroke-width="3" stroke-linejoin="round"/></g>';
  const anchor = '<circle cx="14" cy="31" r="8" fill="#6f6a80" stroke="#aab1ba" stroke-width="2"/><circle cx="14" cy="31" r="3" fill="#1b1a22"/>';
  return (
    `<svg class="fz-svg" viewBox="0 0 ${FUSE_W} ${FUSE_H}" role="img" aria-label="Porażki: ${m.failures} z ${m.limit}" focusable="false">` +
    `<title>Porażki: ${m.failures} z ${m.limit}</title>` +
    anchor +
    `<path d="M22 31 H${x0}" stroke="#d8b57a" stroke-width="6" stroke-linecap="round"/>` +
    cord +
    `<path d="M${x1} 31 H184" stroke="${m.blown ? '#2a2420' : '#d8b57a'}" stroke-width="6" stroke-linecap="round"/>` +
    spark +
    box +
    '</svg>'
  );
}
