// Generated SVG drawings of wires (no external art): an insulated wire with a
// metal terminal on top and a paper tag with the number at the bottom. Face-down
// wires show their back, cut wires are drawn cut in two, special wires have
// their own look. Everything is plain strings, so it is covered by vitest.

import type { SlotState, WireKey } from './types';

/** One colour per value 1-12 (the number on the tag is always there too). */
const PALETTE = [
  '#e53935', // 1 red
  '#fb8c00', // 2 orange
  '#fdd835', // 3 yellow
  '#7cb342', // 4 green
  '#00897b', // 5 teal
  '#29b6f6', // 6 sky blue
  '#3949ab', // 7 indigo
  '#8e24aa', // 8 purple
  '#d81b60', // 9 pink
  '#6d4c41', // 10 brown
  '#cfd8dc', // 11 light grey
  '#37474f', // 12 slate
];

/** Insulation colour of a numbered wire; values beyond 12 get a hue of their own. */
export function valueColor(value: number): string {
  if (Number.isInteger(value) && value >= 1 && value <= PALETTE.length) return PALETTE[value - 1];
  return `hsl(${Math.round((Math.abs(value) * 47) % 360)} 55% 45%)`;
}

export interface WireDrawing {
  /** The wire type when it may be shown, else null (the back is drawn). */
  key: WireKey | null;
  state: SlotState;
  /** The wire belongs to the viewer: a face-down wire with a token is still drawn face up. */
  mine?: boolean;
  /** Seen only by the viewer (a peek). */
  peeked?: boolean;
  /** Info tokens lie in the mark slot in front of the wire, not on the wire. */
  inSlot?: boolean;
  /**
   * A cut wire leaves the tray: draw only the terminal and a short stub with an
   * empty tag outline (the gap keeps its position); the cut wire itself lies in
   * front of the tray (`cutPieceSvg`).
   */
  stub?: boolean;
}

/** What the drawing shows, decided from state and knowledge. */
export interface WireLook {
  kind: 'number' | 'hazard' | 'neutral' | null;
  value: number | null;
  /** Show the wire back (face down). */
  back: boolean;
  cut: boolean;
  /** A public info token lying on the wire: its value, or null. */
  token: number | null;
  /** A small mark that the viewer alone knows this face-down wire. */
  secret: boolean;
  /** The cut wire is gone from the tray: only a stub and an empty tag outline remain. */
  stub: boolean;
}

export function wireLook(d: WireDrawing): WireLook {
  let kind: WireLook['kind'] = null;
  let value: number | null = null;
  if (d.key) {
    const i = d.key.indexOf(':');
    const name = i < 0 ? d.key : d.key.slice(0, i);
    if (name === 'number' || name === 'hazard' || name === 'neutral') kind = name;
    if (name === 'number') value = Number(d.key.slice(i + 1));
  }
  const cut = d.state === 'cut';
  const marked = d.state === 'marked';
  // Another seat's marked wire stays face down; the token shows its value.
  const back = !cut && (kind === null || (marked && !d.mine && kind === 'number'));
  return {
    kind,
    value,
    back,
    cut,
    token: !d.inSlot && marked && kind === 'number' ? value : null,
    secret: d.state === 'hidden' && kind !== null && (d.peeked ?? false),
    stub: cut && (d.stub ?? false),
  };
}

const INK = '#1f1b16';

function terminal(): string {
  return (
    '<rect x="14" y="1" width="12" height="17" rx="2.5" fill="#aeb5bf"/>' +
    '<rect x="14" y="11" width="12" height="2" fill="#8a919b"/>' +
    '<circle cx="20" cy="6" r="2.4" fill="#2a2731"/>'
  );
}

function bodyFill(look: WireLook): string {
  if (look.back) return 'url(#wc-back)';
  if (look.kind === 'hazard') return 'url(#wc-haz)';
  if (look.kind === 'neutral') return 'url(#wc-neu)';
  return valueColor(look.value ?? 0);
}

function body(y: number, h: number, fill: string, shine = true): string {
  return (
    `<rect x="11" y="${y}" width="18" height="${h}" rx="5" fill="${fill}"/>` +
    (shine
      ? `<rect x="14" y="${y + 3}" width="3.2" height="${Math.max(h - 6, 2)}" rx="1.6" fill="#fff" opacity=".28"/>` +
        `<rect x="25.5" y="${y + 3}" width="2.5" height="${Math.max(h - 6, 2)}" rx="1.2" fill="#000" opacity=".18"/>`
      : '')
  );
}

function copperEnd(y: number): string {
  return (
    `<ellipse cx="20" cy="${y}" rx="7.4" ry="2.4" fill="#d9a05b" stroke="#8a5a21" stroke-width=".8"/>` +
    `<path d="M16 ${y - 1} l1 2 M20 ${y - 1.4} v2.8 M24 ${y - 1} l-1 2" stroke="#8a5a21" stroke-width=".7" fill="none"/>`
  );
}

/** Keeps a label upright inside a rotated drawing: turns it back around its own centre. */
function upright(inner: string, un: number, cx: number, cy: number): string {
  return un === 0 ? inner : `<g transform="rotate(${un} ${cx} ${cy})">${inner}</g>`;
}

/** The tag at the foot of a wire: 36 units square (the biggest part of the drawing), y 44 to 80, middle y=62. */
function tag(look: WireLook, un = 0): string {
  const paper = look.back
    ? '<rect x="2" y="44" width="36" height="36" rx="7" fill="#3a3543" stroke="#5a5367" stroke-width="1.4"/>'
    : '<rect x="2" y="44" width="36" height="36" rx="7" fill="#fbf7ea" stroke="#6f685a" stroke-width="1.6"/>';
  const hole = `<circle cx="20" cy="49" r="1.7" fill="${look.back ? '#5a5367' : '#6f685a'}"/>`;
  return paper + hole + upright(tagLabel(look), un, 20, TAG_MID);
}

const TAG_MID = 64;

/** The value (or sign) on a tag, centred around x=20 on a tag whose middle is y=64. */
function tagLabel(look: WireLook): string {
  if (look.back) {
    return '<text x="20" y="71.5" text-anchor="middle" font-size="20" font-weight="800" fill="#8f8799">?</text>';
  }
  if (look.kind === 'number') {
    const v = String(look.value);
    return `<text x="20" y="${v.length > 1 ? 71 : 73}" text-anchor="middle" font-size="${v.length > 1 ? 22 : 27}" font-weight="900" fill="${INK}">${v}</text>`;
  }
  if (look.kind === 'hazard') {
    return (
      '<path d="M20 54 L33 74 H7 Z" fill="#f5c400" stroke="#1b1b1f" stroke-width="1.6" stroke-linejoin="round"/>' +
      '<text x="20" y="72" text-anchor="middle" font-size="15" font-weight="900" fill="#1b1b1f">!</text>'
    );
  }
  return `<circle cx="20" cy="64" r="8" fill="none" stroke="${INK}" stroke-width="2.8"/>`;
}

/** What stays in the tray where a wire was cut: the terminal, a short stub and an empty tag outline. */
function stubShapes(look: WireLook): string {
  return (
    terminal() +
    body(16, 15, bodyFill(look), false) +
    copperEnd(31) +
    '<rect x="2" y="44" width="36" height="36" rx="7" fill="none" stroke="rgba(255,255,255,.28)" stroke-width="1.4" stroke-dasharray="3 3"/>'
  );
}

/**
 * A cut wire as it lies in front of the tray: a short piece with copper ends and
 * its value large on a paper tag below it. `un` keeps the tag upright.
 */
export function cutPieceShapes(look: WireLook): string {
  const fill = bodyFill(look);
  return (
    '<g transform="rotate(-5 20 10)">' +
    `<rect x="3" y="3" width="34" height="13" rx="6.5" fill="${fill}"/>` +
    '<rect x="8" y="5" width="24" height="2.6" rx="1.3" fill="#fff" opacity=".3"/>' +
    '<ellipse cx="3" cy="9.5" rx="2.4" ry="6.2" fill="#d9a05b" stroke="#8a5a21" stroke-width=".8"/>' +
    '<ellipse cx="37" cy="9.5" rx="2.4" ry="6.2" fill="#d9a05b" stroke="#8a5a21" stroke-width=".8"/>' +
    '</g>' +
    '<rect x="4" y="19" width="32" height="26" rx="7" fill="#fbf7ea" stroke="#6f685a" stroke-width="1.6"/>' +
    `<g transform="translate(0 ${32 - TAG_MID})">` +
    tagLabel(look) +
    '</g>'
  );
}

export const CUT_PIECE_VIEWBOX = '0 0 40 48';

/** The cut wire lying in front of a tray as an `<svg>` string (value only: no orientation). */
export function cutPieceSvg(key: WireKey): string {
  const look = wireLook({ key, state: 'cut' });
  return `<svg class="w-svg w-cut-svg" viewBox="${CUT_PIECE_VIEWBOX}" aria-hidden="true" focusable="false">${cutPieceShapes(look)}</svg>`;
}

function coin(value: number, un = 0): string {
  const v = String(value);
  return upright(
    '<circle cx="20" cy="30" r="10.5" fill="#f2b84b" stroke="#a8741a" stroke-width="1.6"/>' +
    '<circle cx="20" cy="30" r="7.8" fill="none" stroke="#a8741a" stroke-width=".7" opacity=".6"/>' +
    `<text x="20" y="${v.length > 1 ? 34.2 : 35}" text-anchor="middle" font-size="${v.length > 1 ? 11.5 : 13}" font-weight="800" fill="#241a05">${v}</text>`,
    un,
    20,
    30,
  );
}

/** A small coin on the corner of a face-up wire that carries a token. */
function cornerCoin(): string {
  return '<circle cx="31" cy="24" r="6.5" fill="#f2b84b" stroke="#a8741a" stroke-width="1.4"/><circle cx="31" cy="24" r="2.4" fill="#a8741a" opacity=".7"/>';
}

function eye(): string {
  return (
    '<path d="M24 30 q8 -9 16 0 q-8 9 -16 0 z" fill="#fff" stroke="#2c6fb5" stroke-width="1.4"/>' +
    '<circle cx="32" cy="30" r="3" fill="#2c6fb5"/>'
  );
}

/** The inner SVG elements of one wire (no `<svg>` wrapper). */
export function wireShapes(look: WireLook, un = 0): string {
  const fill = bodyFill(look);
  if (look.stub) return stubShapes(look);
  if (look.cut) {
    // Two pieces with a gap; the lower one is knocked a little crooked.
    return (
      terminal() +
      body(16, 14, fill) +
      copperEnd(30) +
      '<g transform="translate(1.6 0) rotate(5 20 52)">' +
      body(35, 19, fill) +
      copperEnd(35) +
      '</g>' +
      tag(look, un)
    );
  }
  return (
    terminal() +
    body(16, 38, fill, !look.back) +
    (look.token != null ? (look.back ? coin(look.token, un) : cornerCoin()) : '') +
    tag(look, un) +
    (look.secret ? eye() : '')
  );
}

export const WIRE_VIEWBOX = '0 0 40 80';

/**
 * Which way the terminal of a wire points on the table: `up` for the seat at the
 * bottom (the viewer), `down` for the seat across, `right` for the seat on the
 * left and `left` for the seat on the right. Numbers and tags stay upright.
 */
export type Orient = 'up' | 'down' | 'left' | 'right';

export const ORIENT: Record<Orient, { box: string; transform: string; un: number }> = {
  up: { box: WIRE_VIEWBOX, transform: '', un: 0 },
  down: { box: WIRE_VIEWBOX, transform: 'rotate(180 20 40)', un: 180 },
  right: { box: '0 0 80 40', transform: 'translate(80 0) rotate(90)', un: -90 },
  left: { box: '0 0 80 40', transform: 'translate(0 40) rotate(-90)', un: 90 },
};

/** One wire as an `<svg>` string. Safe for innerHTML: only fixed text and digits go in. */
export function wireSvg(d: WireDrawing, orient: Orient = 'up'): string {
  const look = wireLook(d);
  const o = ORIENT[orient];
  const shapes = wireShapes(look, o.un);
  const inner = o.transform ? `<g transform="${o.transform}">${shapes}</g>` : shapes;
  return `<svg class="w-svg o-${orient}" viewBox="${o.box}" aria-hidden="true" focusable="false">${inner}</svg>`;
}

/** A small wire tag (value chip) for value lists and the token pool. */
export function wireChipSvg(key: WireKey): string {
  const look = wireLook({ key, state: 'hidden', mine: true });
  const v = look.kind === 'number' ? String(look.value) : look.kind === 'hazard' ? '!' : '○';
  const fill = look.kind === 'number' ? valueColor(look.value ?? 0) : look.kind === 'hazard' ? 'url(#wc-haz)' : 'url(#wc-neu)';
  const dark = look.kind === 'number' && [3, 11].includes(look.value ?? 0);
  return (
    '<svg class="w-chip-svg" viewBox="0 0 40 24" aria-hidden="true" focusable="false">' +
    `<rect x="1" y="2" width="38" height="20" rx="10" fill="${fill}" stroke="#0006" stroke-width="1"/>` +
    `<text x="20" y="17" text-anchor="middle" font-size="14" font-weight="800" fill="${dark ? INK : '#fff'}">${v}</text>` +
    '</svg>'
  );
}

/** Patterns shared by all wires; inserted once into the page. */
export function wireDefsSvg(): string {
  return (
    '<svg width="0" height="0" style="position:absolute" aria-hidden="true" focusable="false"><defs>' +
    '<pattern id="wc-haz" width="9" height="9" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">' +
    '<rect width="9" height="9" fill="#c8352b"/><rect width="4.5" height="9" fill="#1b1b1f"/></pattern>' +
    '<pattern id="wc-neu" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">' +
    '<rect width="8" height="8" fill="#e6e9ed"/><rect width="2.4" height="8" fill="#aab1ba"/></pattern>' +
    '<pattern id="wc-back" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">' +
    '<rect width="7" height="7" fill="#454054"/><rect width="2.2" height="7" fill="#58526a"/></pattern>' +
    '<radialGradient id="wc-green" cx="35%" cy="30%" r="80%"><stop offset="0" stop-color="#8be9a4"/><stop offset="1" stop-color="#2f9e55"/></radialGradient>' +
    '</defs></svg>'
  );
}
