// Pure logic of the wire-coop ("Kable") table: view -> render model, the
// pick/confirm interaction on top of the server's legal moves, and the Polish
// log texts. No DOM here, so everything is covered by vitest.

import type {
  EquipmentEffect,
  Spot,
  WireCause,
  WireEquipment,
  WireKey,
  WireLogEvent,
  WireMove,
  WireOutcome,
  WireSlot,
  WireView,
} from './types';

// ---- Wires ----

export interface WireFace {
  key: WireKey;
  kind: string;
  /** Sort position (the number of a numbered wire). */
  pos: number;
  /** The number, or null for special wires. */
  value: number | null;
  /** Short text of a tile. */
  label: string;
  /** Second line of a tile (the sort position of a special wire), or ''. */
  sub: string;
}

/** Splits a key such as `number:5` or `hazard:6.5` into what a tile needs. */
export function parseWire(key: WireKey): WireFace {
  const i = key.indexOf(':');
  const kind = i < 0 ? key : key.slice(0, i);
  const pos = Number(i < 0 ? NaN : key.slice(i + 1));
  const value = kind === 'number' ? pos : null;
  if (kind === 'number') return { key, kind, pos, value, label: String(pos), sub: '' };
  const glyph = kind === 'hazard' ? '!' : '○';
  return { key, kind, pos, value, label: glyph, sub: String(pos) };
}

/** Wire name for texts: `7`, `niebezpieczny 6.5`, `neutralny 6.25`. */
export function wireText(key: WireKey): string {
  const w = parseWire(key);
  if (w.kind === 'number') return w.label;
  return `${w.kind === 'hazard' ? 'niebezpieczny' : 'neutralny'} ${w.sub}`;
}

/** Orders wire keys by sort position (ties by key). */
export function bySortPos(keys: WireKey[]): WireKey[] {
  return [...keys].sort((a, b) => parseWire(a).pos - parseWire(b).pos || a.localeCompare(b));
}

// ---- Seats and positions ----

export const posKey = (seat: number, slot: number): string => `${seat}:${slot}`;
const spotKey = (s: Spot): string => posKey(s.seat, s.slot);

// ---- Render model ----

export interface SlotModel {
  seat: number;
  slot: number;
  state: WireSlot['state'];
  /** The wire when this seat may see it, else null (face down). */
  wire: WireFace | null;
  /** Face down but known to me alone: my own wire, or one I peeked at. */
  secret: boolean;
  /** Another seat's wire that I peeked at. */
  peeked: boolean;
}

export interface RowModel {
  seat: number;
  name: string;
  mine: boolean;
  active: boolean;
  announced: boolean;
  slots: SlotModel[];
  /** Wires not cut yet. */
  uncut: number;
}

/** One row per seat, in seat order, from the receiving seat's view. */
export function buildRows(view: WireView, name: (seat: number) => string): RowModel[] {
  return view.rows.map((row, seat) => {
    const mine = seat === view.player;
    const slots = row.map((s, slot): SlotModel => {
      const wire = s.wire ? parseWire(s.wire) : null;
      const secret = s.state === 'hidden' && wire !== null;
      return { seat, slot, state: s.state, wire, secret, peeked: secret && !mine };
    });
    return {
      seat,
      name: name(seat),
      mine,
      active: view.active === seat,
      announced: view.announced[seat] ?? false,
      slots,
      uncut: slots.filter((s) => s.state !== 'cut').length,
    };
  });
}

/** My row first, then the others in seat order starting after me. */
export function rowOrder(rows: RowModel[], me: number): RowModel[] {
  const n = rows.length;
  return Array.from({ length: n }, (_, i) => rows[(me + i) % n]);
}

/**
 * The sort positions a face-down wire may have, from the nearest wires that
 * are known on each side (rows are sorted, so the order says something).
 * Equal positions are allowed: numbers repeat.
 */
export function slotBounds(row: WireSlot[], slot: number): { lo: number; hi: number } {
  let lo = -Infinity;
  let hi = Infinity;
  for (let i = slot - 1; i >= 0; i--) {
    const w = row[i].wire;
    if (w) {
      lo = parseWire(w).pos;
      break;
    }
  }
  for (let i = slot + 1; i < row.length; i++) {
    const w = row[i].wire;
    if (w) {
      hi = parseWire(w).pos;
      break;
    }
  }
  return { lo, hi };
}

export interface ValueOption {
  wire: WireFace;
  /** The value fits between the known neighbours of the pointed-at wire. */
  plausible: boolean;
}

/** Offered values sorted by position, flagged by whether they can fit the slot. */
export function valueOptions(keys: WireKey[], bounds: { lo: number; hi: number }): ValueOption[] {
  return bySortPos(keys).map((k) => {
    const wire = parseWire(k);
    return { wire, plausible: wire.pos >= bounds.lo && wire.pos <= bounds.hi };
  });
}

// ---- Equipment ----

/** How an equipment card is aimed. `passive` cards act on their own. */
export type EquipmentPlan = 'target' | 'pair' | 'double' | 'passive';

export function equipmentPlan(effect: EquipmentEffect): EquipmentPlan {
  switch (effect.type) {
    case 'peek':
    case 'reveal_parity':
      return 'target';
    case 'compare':
    case 'swap_wires':
      return 'pair';
    case 'double_guess':
      return 'double';
    default:
      return 'passive';
  }
}

interface EquipText {
  name: string;
  hint: string;
}

const EQUIPMENT_TEXT: Record<string, EquipText> = {
  peek: { name: 'Zerknięcie', hint: 'Potajemnie zobacz zakryty kabel innego gracza.' },
  reveal_parity: { name: 'Test parzystości', hint: 'Wszyscy dowiadują się, czy numer zakrytego kabla jest parzysty.' },
  compare: { name: 'Porównanie', hint: 'Wszyscy dowiadują się, czy jeden zakryty kabel jest mniejszy od drugiego.' },
  swap_wires: { name: 'Zamiana kabli', hint: 'Dwa zakryte kable dwóch graczy zamieniają się miejscami.' },
  double_guess: { name: 'Podwójne wskazanie', hint: 'Jedno wskazanie z dwiema wartościami: trafia, jeśli kabel jest którąkolwiek z nich.' },
  absorb_failure: { name: 'Bezpiecznik', hint: 'Działa sam: pochłania jedną porażkę.' },
};

export function equipmentName(eq: Pick<WireEquipment, 'id' | 'effect'>): string {
  return EQUIPMENT_TEXT[eq.effect.type]?.name ?? eq.id;
}

export function equipmentHint(eq: Pick<WireEquipment, 'effect' | 'description'>): string {
  return EQUIPMENT_TEXT[eq.effect.type]?.hint ?? eq.description;
}

// ---- Interaction: pick positions and values on top of the legal moves ----

export type Mode = { type: 'guess' } | { type: 'equip'; id: string } | { type: 'announce' };

export interface WireUi {
  mode: Mode;
  /** Picked wires: one, or two for `pair` equipment. */
  picks: Spot[];
  /** Named values: one for a guess, up to two for a double guess. */
  values: WireKey[];
}

export const initialUi = (): WireUi => ({ mode: { type: 'guess' }, picks: [], values: [] });

function planOf(ui: WireUi, equipment: WireEquipment[]): EquipmentPlan | null {
  if (ui.mode.type !== 'equip') return null;
  const id = ui.mode.id;
  const eq = equipment.find((e) => e.id === id);
  return eq ? equipmentPlan(eq.effect) : null;
}

const sameSpot = (a: Spot, b: Spot): boolean => a.seat === b.seat && a.slot === b.slot;

/** Legal moves of one equipment card. */
export function equipmentMoves(legal: WireMove[], id: string): WireMove[] {
  return legal.filter((m) => 'equipment' in m && m.equipment === id);
}

/** Equipment cards with a legal move now (a card without uses left has none). */
export function usableEquipment(legal: WireMove[]): Set<string> {
  const ids = new Set<string>();
  for (const m of legal) if ('equipment' in m) ids.add(m.equipment);
  return ids;
}

export function soloCutWires(legal: WireMove[]): WireKey[] {
  return bySortPos(legal.flatMap((m) => (m.kind === 'solo_cut' ? [m.wire] : [])));
}

/** The values I may name when pointing at `spot` with a plain guess. */
export function guessValues(legal: WireMove[], spot: Spot): WireKey[] {
  return legal.flatMap((m) => (m.kind === 'guess' && m.target === spot.seat && m.slot === spot.slot ? [m.wire] : []));
}

/** The pairs I may name when pointing at `spot` with a double guess card. */
export function doubleOptions(legal: WireMove[], id: string, spot: Spot): [WireKey, WireKey][] {
  return legal.flatMap((m): [WireKey, WireKey][] =>
    m.kind === 'double_guess' && m.equipment === id && m.target === spot.seat && m.slot === spot.slot
      ? [[m.wire, m.other]]
      : [],
  );
}

/** Values still offered for a double guess at `spot`, given the one already picked. */
export function doubleValues(legal: WireMove[], id: string, spot: Spot, chosen: WireKey[]): WireKey[] {
  const out = new Set<WireKey>();
  for (const [a, b] of doubleOptions(legal, id, spot)) {
    if (chosen.length === 0) {
      out.add(a);
      out.add(b);
    } else if (chosen.length === 1) {
      if (a === chosen[0]) out.add(b);
      if (b === chosen[0]) out.add(a);
    }
  }
  return [...out];
}

/** Wires that can start a pick in the current mode. */
function firstPicks(legal: WireMove[], ui: WireUi, plan: EquipmentPlan | null): Set<string> {
  const out = new Set<string>();
  const add = (seat: number, slot: number) => out.add(posKey(seat, slot));
  if (ui.mode.type === 'guess') {
    for (const m of legal) if (m.kind === 'guess') add(m.target, m.slot);
  } else if (ui.mode.type === 'announce') {
    for (const m of legal) if (m.kind === 'announce') add(-1, m.slot);
  } else if (ui.mode.type === 'equip') {
    for (const m of equipmentMoves(legal, ui.mode.id)) {
      if (plan === 'pair' && (m.kind === 'compare' || m.kind === 'swap_wires')) {
        add(m.a.seat, m.a.slot);
        add(m.b.seat, m.b.slot);
      } else if ('target' in m) add(m.target, m.slot);
    }
  }
  return out;
}

/** Wires partnered with `first` in a pair card. */
function partners(legal: WireMove[], id: string, first: Spot): Set<string> {
  const out = new Set<string>();
  for (const m of equipmentMoves(legal, id)) {
    if (m.kind !== 'compare' && m.kind !== 'swap_wires') continue;
    if (sameSpot(m.a, first)) out.add(spotKey(m.b));
    if (sameSpot(m.b, first)) out.add(spotKey(m.a));
  }
  return out;
}

/**
 * Face-down wires that can be tapped now, as `seat:slot` keys. Announcing
 * targets my own wires, which are keyed with `me` as the seat.
 */
export function pickable(legal: WireMove[], ui: WireUi, equipment: WireEquipment[], me: number): Set<string> {
  const plan = planOf(ui, equipment);
  const first = firstPicks(legal, ui, plan);
  const out = new Set<string>();
  for (const k of first) out.add(k.startsWith('-1:') ? posKey(me, Number(k.slice(3))) : k);
  if (ui.mode.type === 'equip' && plan === 'pair' && ui.picks.length === 1) {
    for (const k of partners(legal, ui.mode.id, ui.picks[0])) out.add(k);
  }
  return out;
}

/** Starts or changes a mode; tapping the active equipment (or announce) again cancels it. */
export function setMode(ui: WireUi, mode: Mode): WireUi {
  const same =
    ui.mode.type === mode.type && (mode.type !== 'equip' || (ui.mode.type === 'equip' && ui.mode.id === mode.id));
  return { mode: same ? { type: 'guess' } : mode, picks: [], values: [] };
}

/** Taps a wire: picks it, or drops the pick when it is tapped again. */
export function tapSlot(ui: WireUi, legal: WireMove[], equipment: WireEquipment[], spot: Spot, me: number): WireUi {
  const key = spotKey(spot);
  if (ui.picks.some((p) => sameSpot(p, spot))) {
    return { ...ui, picks: ui.picks.filter((p) => !sameSpot(p, spot)), values: [] };
  }
  const plan = planOf(ui, equipment);
  const allowed = pickable(legal, ui, equipment, me);
  if (!allowed.has(key)) return ui;
  if (ui.mode.type === 'equip' && plan === 'pair' && ui.picks.length === 1) {
    if (partners(legal, ui.mode.id, ui.picks[0]).has(key)) return { ...ui, picks: [ui.picks[0], spot] };
  }
  return { ...ui, picks: [spot], values: [] };
}

/** Values offered for the current pick (empty until a wire is picked). */
export function offeredValues(ui: WireUi, legal: WireMove[]): WireKey[] {
  const spot = ui.picks[0];
  if (!spot) return [];
  if (ui.mode.type === 'guess') return guessValues(legal, spot);
  if (ui.mode.type === 'equip') return doubleValues(legal, ui.mode.id, spot, ui.values);
  return [];
}

/** Toggles a named value: one for a guess, up to two for a double guess. */
export function toggleValue(ui: WireUi, key: WireKey): WireUi {
  if (ui.values.includes(key)) return { ...ui, values: ui.values.filter((v) => v !== key) };
  const max = ui.mode.type === 'equip' ? 2 : 1;
  const values = max === 1 ? [key] : ui.values.length >= max ? [key] : [...ui.values, key];
  return { ...ui, values };
}

/** The legal move the current picks and values add up to, or null while incomplete. */
export function readyMove(ui: WireUi, legal: WireMove[], equipment: WireEquipment[]): WireMove | null {
  const [p0, p1] = ui.picks;
  if (!p0) return null;
  if (ui.mode.type === 'guess') {
    const wire = ui.values[0];
    if (!wire) return null;
    return legal.find((m) => m.kind === 'guess' && m.target === p0.seat && m.slot === p0.slot && m.wire === wire) ?? null;
  }
  if (ui.mode.type === 'announce') {
    return legal.find((m) => m.kind === 'announce' && m.slot === p0.slot) ?? null;
  }
  const id = ui.mode.id;
  const plan = planOf(ui, equipment);
  const moves = equipmentMoves(legal, id);
  if (plan === 'target') {
    return moves.find((m) => 'target' in m && m.target === p0.seat && m.slot === p0.slot) ?? null;
  }
  if (plan === 'pair') {
    if (!p1) return null;
    const pairs = moves.filter((m) => m.kind === 'compare' || m.kind === 'swap_wires');
    // The picked order first (a compare reads "a below b"), then the reverse.
    return (
      pairs.find((m) => 'a' in m && sameSpot(m.a, p0) && sameSpot(m.b, p1)) ??
      pairs.find((m) => 'a' in m && sameSpot(m.a, p1) && sameSpot(m.b, p0)) ??
      null
    );
  }
  if (plan === 'double') {
    if (ui.values.length !== 2) return null;
    const [x, y] = ui.values;
    return (
      moves.find(
        (m) =>
          m.kind === 'double_guess' &&
          m.target === p0.seat &&
          m.slot === p0.slot &&
          ((m.wire === x && m.other === y) || (m.wire === y && m.other === x)),
      ) ?? null
    );
  }
  return null;
}

// ---- Texts (Polish) ----

export interface TextCtx {
  me: number;
  name(seat: number): string;
  isBot(seat: number): boolean;
  equipment: WireEquipment[];
}

/** Past-tense verb with the feminine ending in brackets for people (bots are masculine). */
function did(ctx: TextCtx, seat: number, verb: string): string {
  return ctx.isBot(seat) ? verb : `${verb}(a)`;
}

/** "3. kabel Ani"-style phrase; names are not declined, so people read "gracza Ola". */
function wireOf(ctx: TextCtx, seat: number, slot: number): string {
  const n = `${slot + 1}.`;
  if (seat === ctx.me) return `Twój ${n} kabel`;
  if (ctx.isBot(seat)) return `${n} kabel Bota ${seat + 1}`;
  return `${n} kabel gracza ${ctx.name(seat)}`;
}

function equipLabel(ctx: TextCtx, id: string): string {
  const eq = ctx.equipment.find((e) => e.id === id);
  return eq ? equipmentName(eq) : id;
}

export function spotText(ctx: TextCtx, s: Spot): string {
  return wireOf(ctx, s.seat, s.slot);
}

/** One log line, e.g. `Bot 2 wskazał 3. kabel gracza Ania: 7 – trafienie`. */
export function logText(ev: WireLogEvent, ctx: TextCtx): string {
  switch (ev.type) {
    case 'guess': {
      const who = `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'wskazał')}`;
      const named = ev.wire ? `: ${wireText(ev.wire)}` : '';
      return `${who} ${wireOf(ctx, ev.target, ev.slot)}${named} – ${ev.hit ? 'trafienie' : 'pudło'}`;
    }
    case 'solo_cut':
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'przeciął')} samodzielnie wszystkie kable ${wireText(ev.wire)} (${ev.count})`;
    case 'double_guess': {
      const who = `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'wskazał')}`;
      const named = ev.wires ? `: ${wireText(ev.wires[0])} lub ${wireText(ev.wires[1])}` : '';
      const result = ev.hit ? `trafienie${ev.cut ? ` (przecięto ${wireText(ev.cut)})` : ''}` : 'pudło';
      return `${who} podwójnie ${wireOf(ctx, ev.target, ev.slot)}${named} – ${result}`;
    }
    case 'announce':
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'ujawnił')} swój ${ev.slot + 1}. kabel: ${wireText(ev.wire)}`;
    case 'parity': {
      const what =
        ev.residue === null
          ? 'nie ma numeru'
          : ev.modulus === 2
            ? ev.residue === 0
              ? 'jest parzysty'
              : 'jest nieparzysty'
            : `daje resztę ${ev.residue} z dzielenia przez ${ev.modulus}`;
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'użył')} karty „${equipLabel(ctx, ev.equipment)}”: ${wireOf(ctx, ev.target, ev.slot)} ${what}`;
    }
    case 'compare': {
      const rel = ev.or_equal ? 'nie jest większy niż' : 'jest mniejszy niż';
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'użył')} karty „${equipLabel(ctx, ev.equipment)}”: ${spotText(ctx, ev.a)} ${rel} ${spotText(ctx, ev.b)}? – ${ev.holds ? 'tak' : 'nie'}`;
    }
    case 'peek':
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'zerknął')} (karta „${equipLabel(ctx, ev.equipment)}”) na ${wireOf(ctx, ev.target, ev.slot)}`;
    case 'swap':
      return `${ctx.name(ev.actor)} ${did(ctx, ev.actor, 'zamienił')} kable (karta „${equipLabel(ctx, ev.equipment)}”): ${spotText(ctx, ev.a)} ↔ ${spotText(ctx, ev.b)}`;
    case 'absorb':
      return `Karta „${equipLabel(ctx, ev.equipment)}” pochłonęła porażkę`;
  }
}

export const CAUSE_TEXT: Record<WireCause, string> = {
  failure_limit: 'Licznik porażek osiągnął limit.',
  hazard: 'Ujawniono niebezpieczny kabel.',
  turn_limit: 'Skończył się limit akcji.',
  stalemate: 'Nikt nie może już wykonać ruchu.',
};

export function outcomeText(o: WireOutcome): { title: string; detail: string } {
  return o.result === 'won'
    ? { title: 'Wygraliście!', detail: 'Wszystkie kable zostały przecięte.' }
    : { title: 'Przegraliście', detail: CAUSE_TEXT[o.cause] ?? '' };
}

/** What the status line says: whose turn it is, or how the game ended. */
export function turnText(view: WireView, ctx: TextCtx): string {
  if (view.outcome) return outcomeText(view.outcome).title;
  if (view.active === null) return '';
  if (view.active === ctx.me) return 'Twoja kolej';
  return `Kolej: ${ctx.isBot(view.active) ? `Bot ${view.active + 1}` : ctx.name(view.active)}`;
}

/** Short Polish notes on the mission rules in effect, for the rules panel. */
export function ruleNotes(view: WireView): string[] {
  const wires = view.wires;
  const notes: string[] = [];
  const nums = wires.filter((w) => w.kind === 'number');
  if (nums.length) {
    const lo = Math.min(...nums.map((w) => w.value ?? Infinity));
    const hi = Math.max(...nums.map((w) => w.value ?? -Infinity));
    notes.push(`Kable numerowane ${lo}–${hi}, po ${nums[0].copies} z każdego numeru (rzędy są posortowane rosnąco).`);
  }
  const hazards = wires.filter((w) => w.kind === 'hazard');
  if (hazards.length) notes.push(`Niebezpieczne kable (!) kończą grę przegraną, gdy zostaną ujawnione: ${hazards.length}.`);
  const neutral = wires.filter((w) => w.kind === 'neutral');
  if (neutral.length) notes.push(`Kable neutralne (○) nie mają numeru, ale też trzeba je przeciąć: ${neutral.length} rodzaje.`);
  if (!view.toggles.solo_cut) notes.push('Samodzielne cięcie jest wyłączone.');
  if (!view.toggles.public_claims) notes.push('Wartość nazwana w nieudanym wskazaniu pozostaje tajna.');
  if (view.rules.hidden_tokens) notes.push('Nieudane wskazanie nie zostawia znacznika.');
  if (view.rules.communication) notes.push('Każdy gracz może raz ujawnić jeden swój kabel.');
  if (view.rules.sequence.length) {
    const groups = view.rules.sequence.map((g) => {
      const ps = g.map((k) => parseWire(k).pos);
      return ps.length > 1 ? `${Math.min(...ps)}–${Math.max(...ps)}` : String(ps[0]);
    });
    notes.push(`Kolejność cięcia: ${groups.join(' → ')}.`);
  }
  if (view.rules.turn_limit !== null) notes.push(`Limit akcji: ${view.rules.turn_limit}.`);
  return notes;
}
