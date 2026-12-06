// Card templates of the Kable table, generated as SVG (no external art): the
// green progress token, the info token, the mission card (front = setup, back =
// rules), the helper card (front = unused, back = used) and the equipment card
// (number, name, effect, uses left, locked with its unlock condition and
// progress, or unlocked). Every template is data-driven: a small model built
// from the view or the mission list goes in, an SVG string comes out. All
// drawings are original; they share a card shape (rounded corners, a frame with
// rivets, a hexagonal number badge) and differ by accent colour and layout.
// Pure strings, covered by vitest. Flipping is done by wire-table.ts (CSS).

import { cardBlocks } from './games';
import type { MissionInfo, WireEquipment, WireHelper } from './types';
import { greenTokenShapes } from './wire-track';

export const CARD_W = 240;
export const CARD_H = 340;

const INK = '#2b2418';
const PAPER = '#f1ead8';

/** Escapes text for SVG. */
export function esc(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

// ---- Text fitting ----

/** Breaks `text` into lines of at most `maxChars` characters (long words are cut). */
export function wrapText(text: string, maxChars: number): string[] {
  const out: string[] = [];
  let line = '';
  for (let word of text.split(/\s+/).filter(Boolean)) {
    while (word.length > maxChars) {
      if (line) {
        out.push(line);
        line = '';
      }
      out.push(word.slice(0, maxChars));
      word = word.slice(maxChars);
    }
    if (!line) line = word;
    else if (line.length + 1 + word.length <= maxChars) line += ` ${word}`;
    else {
      out.push(line);
      line = word;
    }
  }
  if (line) out.push(line);
  return out;
}

/** The text up to the first full stop (or cut with an ellipsis after `max` characters). */
export function shorten(text: string, max: number): string {
  const t = text.replace(/\s+/g, ' ').trim();
  const dot = t.search(/[.!?](\s|$)/);
  const first = dot >= 0 ? t.slice(0, dot + 1) : t;
  return first.length <= max ? first : `${first.slice(0, max - 1).trimEnd()}…`;
}

export interface Para {
  text: string;
  bold?: boolean;
}

export interface FitLine {
  text: string;
  bold: boolean;
}

export interface Fit {
  size: number;
  lineH: number;
  lines: FitLine[];
  /** Some text did not fit and was cut. */
  cut: boolean;
}

/** Picks the biggest font size at which the paragraphs fit a box (cuts the rest with an ellipsis). */
export function fitParagraphs(paras: Para[], width: number, height: number, sizes = [13, 12, 11, 10, 9]): Fit {
  let last: Fit = { size: sizes[sizes.length - 1], lineH: 0, lines: [], cut: false };
  for (const size of sizes) {
    const lineH = Math.round(size * 1.28 * 10) / 10;
    const max = Math.max(8, Math.floor(width / (size * 0.5)));
    const lines: FitLine[] = [];
    for (const p of paras) for (const l of wrapText(p.text, max)) lines.push({ text: l, bold: p.bold ?? false });
    const rows = Math.max(1, Math.floor(height / lineH));
    last = { size, lineH, lines, cut: false };
    if (lines.length <= rows) return last;
    last = { size, lineH, lines: lines.slice(0, rows), cut: true };
  }
  const l = last.lines;
  if (last.cut && l.length) l[l.length - 1] = { ...l[l.length - 1], text: `${l[l.length - 1].text.replace(/…$/, '').slice(0, -1)}…` };
  return last;
}

function textBlock(fit: Fit, x: number, y: number, fill = INK, boldFill = fill): string {
  return fit.lines
    .map(
      (l, i) =>
        `<text x="${x}" y="${y + i * fit.lineH}" font-size="${fit.size}" ${l.bold ? `font-weight="800" fill="${boldFill}"` : `fill="${fill}"`}>${esc(l.text)}</text>`,
    )
    .join('');
}

// ---- Shared card chrome ----

interface Accent {
  frame: string;
  band: string;
  soft: string;
}

const ACCENT = {
  mission: { frame: '#2f6f73', band: '#1f4d52', soft: '#d5e6e1' },
  helper: { frame: '#3b5ea8', band: '#27427a', soft: '#d9e2f5' },
  equipment: { frame: '#a8741a', band: '#7a5210', soft: '#f3e2bb' },
} satisfies Record<string, Accent>;

function rivets(color: string): string {
  return [[14, 14], [226, 14], [14, 326], [226, 326]].map(([x, y]) => `<circle cx="${x}" cy="${y}" r="3.2" fill="${color}" opacity=".75"/>`).join('');
}

/** The card body: a rounded card with a double frame and rivets. */
function chrome(a: Accent, paper = PAPER): string {
  return (
    `<rect x="2" y="2" width="${CARD_W - 4}" height="${CARD_H - 4}" rx="18" fill="${paper}" stroke="${a.frame}" stroke-width="4"/>` +
    `<rect x="9" y="9" width="${CARD_W - 18}" height="${CARD_H - 18}" rx="12" fill="none" stroke="${a.frame}" stroke-width="1.2" opacity=".7"/>` +
    rivets(a.frame)
  );
}

/** A hexagonal number badge. */
function badge(n: number | string, cx: number, cy: number, a: Accent, r = 20): string {
  const pts = Array.from({ length: 6 }, (_, i) => {
    const t = (Math.PI / 3) * i + Math.PI / 6;
    return `${(cx + r * Math.cos(t)).toFixed(1)},${(cy + r * Math.sin(t)).toFixed(1)}`;
  }).join(' ');
  const s = String(n);
  return (
    `<polygon points="${pts}" fill="${a.band}" stroke="#f4efe2" stroke-width="2"/>` +
    `<text x="${cx}" y="${cy + 6.5}" text-anchor="middle" font-size="${s.length > 1 ? 17 : 20}" font-weight="800" fill="#f4efe2">${esc(s)}</text>`
  );
}

function wrapSvg(inner: string, cls: string, label: string): string {
  return (
    `<svg class="wc-card ${cls}" viewBox="0 0 ${CARD_W} ${CARD_H}" role="img" aria-label="${esc(label)}" focusable="false">` +
    `<title>${esc(label)}</title><g font-family="system-ui,Segoe UI,Roboto,sans-serif">${inner}</g></svg>`
  );
}

// ---- Tokens ----

/** The green progress token (a standalone drawing). `on` = lying on a number, else under it. */
export function greenTokenSvg(on = true): string {
  return (
    `<svg class="wc-token green${on ? ' on' : ' under'}" viewBox="0 0 40 40" role="img" aria-label="Zielony żeton" focusable="false">` +
    '<defs><radialGradient id="wc-green-t" cx="35%" cy="30%" r="80%"><stop offset="0" stop-color="#8be9a4"/><stop offset="1" stop-color="#2f9e55"/></radialGradient></defs>' +
    greenTokenShapes(20, 20, 16).replace('url(#wc-green)', 'url(#wc-green-t)') +
    '</svg>'
  );
}

export interface InfoToken {
  /** The value shown, or null for a blank token. */
  value: number | null;
  /** False when the token may be one off (mission rule `adjacent`). */
  exact: boolean;
  /** Shown instead of a number (`!` for a hazard, `○` for a neutral wire). */
  glyph?: string;
}

/** The info token that lies in a mark slot: a gold coin with the value. */
export function infoTokenSvg(t: InfoToken): string {
  const v = t.value === null ? (t.glyph ?? '') : String(t.value);
  return (
    `<svg class="wc-token info${t.exact ? '' : ' fuzzy'}" viewBox="0 0 40 40" role="img" aria-label="Żeton${v ? ` ${v}` : ''}" focusable="false">` +
    '<circle cx="20" cy="21.5" r="17" fill="#000" opacity=".28"/>' +
    '<circle cx="20" cy="20" r="17" fill="#f2b84b" stroke="#a8741a" stroke-width="2"/>' +
    '<circle cx="20" cy="20" r="12.6" fill="none" stroke="#a8741a" stroke-width="1" opacity=".65"/>' +
    `<text x="20" y="${v.length > 1 ? 26 : 27}" text-anchor="middle" font-size="${v.length > 1 ? 17 : 21}" font-weight="800" fill="#241a05">${esc(v)}</text>` +
    (t.exact ? '' : '<text x="32" y="12" text-anchor="middle" font-size="12" font-weight="900" fill="#7a2a14">±</text>') +
    '</svg>'
  );
}

// ---- Mission card ----

export interface MissionCardModel {
  id: string;
  number: number;
  title: string;
  /** The setup lines of the front. */
  front: string[];
  /** The back: the full rules cut to their first sentences (the full text is in the rules panel). */
  back: { heading: string | null; text: string }[];
}

export function missionCardModel(m: MissionInfo): MissionCardModel {
  return {
    id: m.id,
    number: m.number,
    title: m.title,
    front: cardBlocks(m.card.front).flatMap((b) => (b.heading ? [b.heading, ...b.lines] : b.lines)),
    back: cardBlocks(m.card.back).map((b) => ({ heading: b.heading, text: shorten(b.lines.join(' '), 80) })),
  };
}

export type CardSide = 'front' | 'back';

/** One side of a mission card: the front is the setup, the back the rules. */
export function missionCardSvg(m: MissionCardModel, side: CardSide): string {
  const a = ACCENT.mission;
  const head =
    `<rect x="9" y="9" width="${CARD_W - 18}" height="72" rx="12" fill="${a.band}"/>` +
    `<rect x="9" y="60" width="${CARD_W - 18}" height="21" fill="${a.band}"/>` +
    badge(m.number, 38, 42, a, 21);
  const title = fitParagraphs([{ text: m.title, bold: true }], 150, 52, [17, 15, 13.5, 12]);
  const titleSvg = textBlock(title, 68, 38 - ((title.lines.length - 1) * title.lineH) / 2 + title.size * 0.35, '#f4efe2');
  let body: string;
  if (side === 'front') {
    const ribbon = `<rect x="22" y="92" width="${CARD_W - 44}" height="18" rx="9" fill="${a.soft}" stroke="${a.frame}" stroke-width="1"/><text x="${CARD_W / 2}" y="105" text-anchor="middle" font-size="10.5" font-weight="800" letter-spacing="1.4" fill="${a.band}">PRZYGOTOWANIE</text>`;
    const fit = fitParagraphs(
      m.front.map((t) => ({ text: t })),
      190,
      196,
      [12.5, 11.5, 10.5, 9.5],
    );
    body = ribbon + textBlock(fit, 24, 128, INK);
  } else {
    const ribbon = `<rect x="22" y="92" width="${CARD_W - 44}" height="18" rx="9" fill="${a.soft}" stroke="${a.frame}" stroke-width="1"/><text x="${CARD_W / 2}" y="105" text-anchor="middle" font-size="10.5" font-weight="800" letter-spacing="1.4" fill="${a.band}">ZASADY</text>`;
    const paras: Para[] = m.back.flatMap((b) => [...(b.heading ? [{ text: b.heading, bold: true }] : []), { text: b.text }]);
    const fit = fitParagraphs(paras, 192, 202, [11.5, 10.5, 9.5, 8.5]);
    body = ribbon + textBlock(fit, 24, 126, INK, a.band);
  }
  const bg = side === 'back' ? '#e6efe9' : PAPER;
  return wrapSvg(chrome(a, bg) + head + titleSvg + body, `mission ${side}`, `Misja ${m.number}: ${m.title} (${side === 'front' ? 'awers' : 'rewers'})`);
}

// ---- Helper card ----

export interface HelperCardModel {
  seat: number;
  id: string;
  name: string;
  hint: string;
  used: boolean;
  /** `front` while unused, `back` once used. */
  side: CardSide;
}

const HELPER_HINT: Record<string, string> = {
  double_detector: 'Raz w grze: wskaż dwa zakryte kable na jednym stojaku i nazwij swój kabel.',
};

export function helperCardModel(hp: WireHelper): HelperCardModel {
  return {
    seat: hp.seat,
    id: hp.id,
    name: hp.name,
    hint: HELPER_HINT[hp.effect.type] ?? hp.description,
    used: hp.used,
    side: hp.side ?? (hp.used ? 'back' : 'front'),
  };
}

/** Two crossed probes: the double detector. */
function detectorIcon(cx: number, cy: number, color: string): string {
  return (
    `<g transform="translate(${cx} ${cy})" fill="none" stroke="${color}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round">` +
    '<path d="M-22 -22 L-4 -4 M22 -22 L4 -4"/><path d="M-4 -4 L-10 12 M4 -4 L10 12"/>' +
    `<circle cx="-12" cy="20" r="6" fill="${color}" stroke="none" opacity=".25"/><circle cx="12" cy="20" r="6" fill="${color}" stroke="none" opacity=".25"/>` +
    '<circle cx="-12" cy="20" r="6"/><circle cx="12" cy="20" r="6"/></g>'
  );
}

/** One side of a helper card: the front while unused, the back (greyed, stamped) once used. */
export function helperCardSvg(m: HelperCardModel, side: CardSide = m.side): string {
  const a = ACCENT.helper;
  const used = side === 'back';
  const fit = fitParagraphs([{ text: m.hint }], 188, 78, [12.5, 11.5, 10.5]);
  const front =
    chrome(a) +
    `<rect x="9" y="9" width="${CARD_W - 18}" height="44" rx="12" fill="${a.band}"/><rect x="9" y="36" width="${CARD_W - 18}" height="17" fill="${a.band}"/>` +
    `<text x="${CARD_W / 2}" y="38" text-anchor="middle" font-size="14" font-weight="800" letter-spacing="1.6" fill="#f4efe2">POMOCNIK</text>` +
    `<circle cx="${CARD_W / 2}" cy="128" r="50" fill="${a.soft}" stroke="${a.frame}" stroke-width="2"/>` +
    detectorIcon(CARD_W / 2, 126, a.band) +
    `<text x="${CARD_W / 2}" y="206" text-anchor="middle" font-size="16" font-weight="800" fill="${INK}">${esc(m.name)}</text>` +
    textBlock(fit, 26, 232, INK) +
    `<rect x="62" y="296" width="116" height="22" rx="11" fill="#5f7f4a"/><text x="${CARD_W / 2}" y="311" text-anchor="middle" font-size="12" font-weight="800" letter-spacing="1.2" fill="#fff">GOTOWY</text>`;
  const back =
    chrome({ frame: '#7d7a86', band: '#55525f', soft: '#e2e0e6' }, '#d8d6dc') +
    `<circle cx="${CARD_W / 2}" cy="128" r="50" fill="#c9c7cf" stroke="#7d7a86" stroke-width="2"/>` +
    detectorIcon(CARD_W / 2, 126, '#8f8c98') +
    `<text x="${CARD_W / 2}" y="206" text-anchor="middle" font-size="16" font-weight="800" fill="#55525f">${esc(m.name)}</text>` +
    `<g transform="rotate(-14 ${CARD_W / 2} 262)"><rect x="46" y="238" width="148" height="46" rx="8" fill="none" stroke="#a23a2e" stroke-width="4"/><text x="${CARD_W / 2}" y="272" text-anchor="middle" font-size="26" font-weight="900" letter-spacing="3" fill="#a23a2e">UŻYTY</text></g>`;
  return wrapSvg(used ? back : front, `helper ${used ? 'used back' : 'unused front'}`, `Pomocnik ${m.name}: ${used ? 'użyty' : 'gotowy'}`);
}

// ---- Equipment card ----

export interface EquipmentCardModel {
  id: string;
  number: number | null;
  name: string;
  hint: string;
  effect: string;
  uses: number;
  usesLeft: number;
  locked: boolean;
  /** `Potnij 2× numer 1`, or null without a condition. */
  unlockText: string | null;
  progress: { have: number; need: number } | null;
}

export function unlockText(eq: Pick<WireEquipment, 'unlock'>): string | null {
  const c = eq.unlock?.cut;
  return c ? `Potnij ${c.count}× numer ${c.value}` : null;
}

/** The model of an equipment card; `name` and `hint` come from wire.ts (Polish texts). */
export function equipmentCardModel(eq: WireEquipment, name: string, hint: string): EquipmentCardModel {
  const locked = eq.unlocked === false;
  return {
    id: eq.id,
    number: eq.number ?? null,
    name,
    hint,
    effect: eq.effect.type,
    uses: eq.uses,
    usesLeft: eq.uses_left,
    locked,
    unlockText: unlockText(eq),
    progress: eq.progress ?? null,
  };
}

/** A small drawing of what a card does. */
function effectIcon(type: string, cx: number, cy: number, color: string): string {
  const g = (inner: string) => `<g transform="translate(${cx} ${cy})" fill="none" stroke="${color}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round">${inner}</g>`;
  switch (type) {
    case 'peek':
      return g('<path d="M-26 0 Q0 -24 26 0 Q0 24 -26 0 Z"/><circle r="8" fill="' + color + '" stroke="none"/>');
    case 'reveal_parity':
      return g(`<path d="M-24 -10 h14 M-24 10 h14 M6 -14 l16 28 M22 -14 l-16 28"/><text x="-2" y="6" font-size="0"></text>`);
    case 'compare':
      return g('<path d="M-22 0 L10 -18 M-22 0 L10 18"/><path d="M16 -10 h10 M16 10 h10"/>');
    case 'swap_wires':
      return g('<path d="M-24 -10 H20 M12 -18 L22 -10 L12 -2 M24 12 H-20 M-12 4 L-22 12 L-12 20"/>');
    case 'double_guess':
      return g('<circle cx="-12" r="14"/><circle cx="12" r="14"/><circle cx="-12" r="3" fill="' + color + '" stroke="none"/><circle cx="12" r="3" fill="' + color + '" stroke="none"/>');
    case 'absorb_failure':
      return g('<path d="M-24 0 H-6 M6 0 H24"/><path d="M-6 -12 L-6 12 M6 -12 L6 12"/><path d="M0 -22 L5 -10 L-5 -2 L1 10" stroke-width="3"/>');
    default:
      return g('<circle r="18"/><path d="M0 -8 V2 M0 9 V10"/>');
  }
}

function usesBolts(left: number, total: number, cx: number, y: number, color: string): string {
  const n = Math.min(total, 6);
  const gap = 20;
  const x0 = cx - ((n - 1) * gap) / 2;
  let out = '';
  for (let i = 0; i < n; i++) {
    const on = i < left;
    out += `<path d="M${x0 + i * gap + 2} ${y - 9} l-8 10 h6 l-3 9 l9 -11 h-6 z" fill="${on ? color : 'none'}" stroke="${on ? '#5a3b08' : '#8a8592'}" stroke-width="1.4" stroke-linejoin="round"/>`;
  }
  return out;
}

/** An equipment card, locked (with the unlock condition and progress) or unlocked. */
export function equipmentCardSvg(m: EquipmentCardModel): string {
  const a = m.locked ? { frame: '#7d7a86', band: '#55525f', soft: '#e2e0e6' } : ACCENT.equipment;
  const fit = fitParagraphs([{ text: m.hint }], 192, m.locked ? 48 : 96, [12, 11, 10, 9.5]);
  let inner =
    chrome(a, m.locked ? '#dcdae0' : PAPER) +
    `<rect x="9" y="9" width="${CARD_W - 18}" height="58" rx="12" fill="${a.band}"/><rect x="9" y="44" width="${CARD_W - 18}" height="23" fill="${a.band}"/>` +
    (m.number !== null ? badge(m.number, 38, 38, a, 21) : '') +
    textBlock(fitParagraphs([{ text: m.name, bold: true }], 148, 40, [16, 14, 12.5]), m.number !== null ? 68 : 24, 36, '#f4efe2') +
    `<circle cx="${CARD_W / 2}" cy="104" r="31" fill="${a.soft}" stroke="${a.frame}" stroke-width="2"/>` +
    effectIcon(m.effect, CARD_W / 2, 104, a.band) +
    textBlock(fit, 24, 156, m.locked ? '#55525f' : INK) +
    usesBolts(m.usesLeft, m.uses, CARD_W / 2, 292, '#f2b84b');
  if (m.locked) {
    const p = m.progress;
    const need = p ? Math.min(p.need, 8) : 0;
    const have = p ? Math.min(p.have, need) : 0;
    const gap = 22;
    const x0 = CARD_W / 2 - ((need - 1) * gap) / 2;
    let steps = '';
    for (let i = 0; i < need; i++) {
      steps += `<circle cx="${x0 + i * gap}" cy="257" r="7" fill="${i < have ? '#2f9e55' : 'none'}" stroke="${i < have ? '#1d6b36' : '#55525f'}" stroke-width="2"/>`;
    }
    inner +=
      `<rect x="16" y="212" width="${CARD_W - 32}" height="60" rx="10" fill="#1f1d27" opacity=".88"/>` +
      // padlock
      '<g transform="translate(36 232)" fill="none" stroke="#f5c400" stroke-width="2.6" stroke-linecap="round"><rect x="-8" y="-1" width="16" height="12" rx="2.5" fill="#f5c400"/><path d="M-5 -1 V-5 a5 5 0 0 1 10 0 V-1"/></g>' +
      `<text x="52" y="237" font-size="12" font-weight="800" fill="#f4efe2">${esc(m.unlockText ?? 'Zablokowana')}</text>` +
      steps +
      (p ? `<text x="${CARD_W - 28}" y="237" text-anchor="end" font-size="11" font-weight="800" fill="#f5c400">${p.have}/${p.need}</text>` : '');
  } else {
    inner += `<rect x="62" y="306" width="116" height="20" rx="10" fill="#5f7f4a"/><text x="${CARD_W / 2}" y="320" text-anchor="middle" font-size="11.5" font-weight="800" letter-spacing="1.2" fill="#fff">GOTOWA</text>`;
  }
  const label = m.locked
    ? `Karta ${m.name}: zablokowana${m.unlockText ? ` (${m.unlockText}${m.progress ? `, ${m.progress.have}/${m.progress.need}` : ''})` : ''}`
    : `Karta ${m.name}: odblokowana, użyć: ${m.usesLeft}/${m.uses}`;
  return wrapSvg(inner, `equipment ${m.locked ? 'locked' : 'unlocked'}`, label);
}
