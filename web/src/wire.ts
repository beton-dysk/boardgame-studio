// Pure logic of the wire-coop ("Kable") table: view -> render model, the
// pick/confirm interaction on top of the server's legal moves, and the Polish
// log texts. No DOM here, so everything is covered by vitest.

import type {
  EquipmentEffect,
  Spot,
  WireCause,
  WireEquipment,
  WireHelper,
  WireKey,
  WireAbility,
  WireLogEvent,
  WireMark,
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

// ---- Places ----

export const spotKey = (s: Spot): string => `${s.stand}:${s.slot}`;
export const sameSpot = (a: Spot, b: Spot): boolean => a.stand === b.stand && a.slot === b.slot;
const contains = (list: Spot[], s: Spot): boolean => list.some((x) => sameSpot(x, s));
const subset = (a: Spot[], b: Spot[]): boolean => a.every((x) => contains(b, x));

// ---- Render model ----

export interface SlotModel {
  stand: number;
  slot: number;
  state: WireSlot['state'];
  /** The wire when this seat may see it, else null (face down). */
  wire: WireFace | null;
  /** On a stand of mine. */
  mine: boolean;
  /** Face down but known to me alone: my own wire, or one I peeked at. */
  secret: boolean;
  /** Another seat's wire that I peeked at. */
  peeked: boolean;
  /** The token in the mark slot in front of the wire (it stays after the cut), or null. */
  mark: SlotMark | null;
}

/** A token in a mark slot: the value it shows, whether that is the wire's own value. */
export interface SlotMark {
  key: WireKey;
  /** The number on the token, or null for a token without a number. */
  value: number | null;
  /** The token may be one off (mission rule `adjacent`). */
  fuzzy: boolean;
  /** I know my own wire and it differs from what the token shows. */
  differs: boolean;
}

/** The mark of a slot; a server without `mark` still has a token on a `marked` wire. */
export function markOf(slot: { state: string; wire: WireKey | null; mark?: WireMark | null }, mine: boolean): SlotMark | null {
  const m = slot.mark ?? (slot.state === 'marked' && slot.wire ? { wire: slot.wire, exact: true } : null);
  if (!m) return null;
  const face = parseWire(m.wire);
  return {
    key: m.wire,
    value: face.value,
    fuzzy: !m.exact,
    differs: mine && slot.wire !== null && slot.wire !== m.wire,
  };
}

export interface StandModel {
  stand: number;
  /** The seat that holds the stand. */
  seat: number;
  name: string;
  mine: boolean;
  active: boolean;
  announced: boolean;
  /** Number of this stand among its owner's stands (1-based) and how many the owner holds. */
  index: number;
  count: number;
  /** `Twój stojak 1/2`, `Ania · stojak 2/2`, `Bot 2`. */
  title: string;
  slots: SlotModel[];
  /** Wires not cut yet. */
  uncut: number;
}

/** One model per stand, in stand order, from the receiving seat's view. */
export function buildStands(view: WireView, name: (seat: number) => string, spectator = false): StandModel[] {
  return view.stands.map((row, stand) => {
    const seat = view.owners[stand];
    const mine = seat === view.player;
    const count = view.owners.filter((o) => o === seat).length;
    const index = view.owners.slice(0, stand + 1).filter((o) => o === seat).length;
    const slots = row.map((s, slot): SlotModel => {
      const wire = s.wire ? parseWire(s.wire) : null;
      const secret = s.state === 'hidden' && wire !== null;
      return { stand, slot, state: s.state, wire, mine, secret, peeked: secret && !mine, mark: markOf(s, mine) };
    });
    const part = count > 1 ? ` ${index}/${count}` : '';
    const title = mine && !spectator ? `Twój stojak${part}` : count > 1 ? `${name(seat)} · stojak${part}` : name(seat);
    return {
      stand,
      seat,
      name: name(seat),
      mine,
      active: view.active === seat,
      announced: view.announced[seat] ?? false,
      index,
      count,
      title,
      slots,
      uncut: slots.filter((s) => s.state !== 'cut').length,
    };
  });
}

// ---- Setup marks: the token pool ----

export interface PoolEntry {
  key: WireKey;
  value: number;
  left: number;
  /** Tokens per value at the start (always at least 2). */
  total: number;
}

/** The token pool by value, ascending. */
export function tokenPool(view: WireView): PoolEntry[] {
  return Object.entries(view.tokens_left)
    .map(([key, left]) => ({ key, value: parseWire(key).pos, left, total: Math.max(2, left) }))
    .sort((a, b) => a.value - b.value);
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
  double_guess: {
    name: 'Podwójne wskazanie',
    hint: 'Jedno wskazanie, w którym wybierasz dwa swoje kable o różnych wartościach: trafia, jeśli kabel ma którąkolwiek z nich.',
  },
  absorb_failure: { name: 'Bezpiecznik', hint: 'Działa sam: pochłania jedną porażkę.' },
};

export function equipmentName(eq: Pick<WireEquipment, 'id' | 'effect'>): string {
  return EQUIPMENT_TEXT[eq.effect.type]?.name ?? eq.id;
}

export function equipmentHint(eq: Pick<WireEquipment, 'effect' | 'description'>): string {
  return EQUIPMENT_TEXT[eq.effect.type]?.hint ?? eq.description;
}

// ---- Interaction: pick places on top of the legal moves ----

export type Mode =
  | { type: 'guess' }
  | { type: 'equip'; id: string }
  | { type: 'announce' }
  | { type: 'detector' }
  /** A solo cut of all my wires of one value, waiting for its confirmation. */
  | { type: 'solo'; wire: WireKey };

export interface WireUi {
  mode: Mode;
  /** Picked target wires: one for a guess, two for the detector and for pair cards. */
  picks: Spot[];
  /** Picked own wires: the wire I name (two for a double guess), or the one I mark. */
  owns: Spot[];
}

export const initialUi = (): WireUi => ({ mode: { type: 'guess' }, picks: [], owns: [] });

/** A legal move seen as the places it needs: targets to point at and own wires to name. */
export interface Tuple {
  move: WireMove;
  targets: Spot[];
  owns: Spot[];
}

function tupleOf(m: WireMove): Tuple | null {
  switch (m.kind) {
    case 'mark':
    case 'announce':
      return { move: m, targets: [], owns: [m.own] };
    case 'guess':
      return { move: m, targets: [m.target], owns: [m.own] };
    case 'double_guess':
      return { move: m, targets: [m.target], owns: [m.own, m.other] };
    case 'double_detector':
      return { move: m, targets: [m.a, m.b], owns: [m.own] };
    case 'reveal_parity':
    case 'peek':
      return { move: m, targets: [m.target], owns: [] };
    case 'compare':
    case 'swap_wires':
      return { move: m, targets: [m.a, m.b], owns: [] };
    default:
      return null;
  }
}

/** Is the setup mark going on (the legal moves are marks)? */
export const isMarking = (legal: WireMove[]): boolean => legal.some((m) => m.kind === 'mark');

/** The legal moves the current mode can build, as tuples of places. */
export function tuplesOf(legal: WireMove[], ui: WireUi): Tuple[] {
  const want = (m: WireMove): boolean => {
    if (m.kind === 'mark') return true;
    if (isMarking(legal)) return false;
    switch (ui.mode.type) {
      case 'guess':
        return m.kind === 'guess';
      case 'detector':
        return m.kind === 'double_detector';
      case 'announce':
        return m.kind === 'announce';
      case 'equip':
        return 'equipment' in m && m.equipment === ui.mode.id;
      case 'solo':
        return false;
    }
  };
  return legal.filter(want).flatMap((m) => tupleOf(m) ?? []);
}

/** How many targets and own wires the current mode needs. */
export function needs(tuples: Tuple[]): { targets: number; owns: number } {
  const first = tuples[0];
  return first ? { targets: first.targets.length, owns: first.owns.length } : { targets: 0, owns: 0 };
}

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

/** Can the helper's double detector be used now? */
export const detectorReady = (legal: WireMove[]): boolean => legal.some((m) => m.kind === 'double_detector');

/** Can I use this helper card now (it is mine, unused, and the double detector is legal)? */
export function helperUsable(helper: Pick<WireHelper, 'seat' | 'used'> | undefined, view: WireView, legal: WireMove[]): boolean {
  return !!helper && helper.seat === view.player && !helper.used && view.active === view.player && !view.outcome && detectorReady(legal);
}

export function soloCutWires(legal: WireMove[]): WireKey[] {
  return bySortPos(legal.flatMap((m) => (m.kind === 'solo_cut' ? [m.wire] : [])));
}

/** My uncut wires of one value: the ones a solo cut of it would cut. */
export function soloSpots(view: WireView, wire: WireKey): Spot[] {
  const out: Spot[] = [];
  view.stands.forEach((row, stand) => {
    if (view.owners[stand] !== view.player) return;
    row.forEach((s, slot) => {
      if (s.state !== 'cut' && s.wire === wire) out.push({ stand, slot });
    });
  });
  return out;
}

/** Can I announce one of my wires now (mission rule `communication`)? */
export function announceReady(legal: WireMove[]): boolean {
  return legal.some((m) => m.kind === 'announce');
}

export interface Pickable {
  targets: Set<string>;
  owns: Set<string>;
}

/**
 * The places that can be tapped next. Targets and own wires may be tapped in
 * any order; a tap must stay inside some legal move together with what is
 * already picked. A single pick is replaced by a tap on another wire; a full
 * set of two or more target picks (detector, pair cards) is
 * never reset by a further tap: only the picked wires stay tappable (to unpick).
 */
export function pickable(legal: WireMove[], ui: WireUi): Pickable {
  const tuples = tuplesOf(legal, ui);
  const n = needs(tuples);
  const targets = new Set<string>();
  const owns = new Set<string>();
  for (const t of tuples) {
    const ownFits = subset(ui.owns, t.owns);
    const tgtFits = subset(ui.picks, t.targets);
    if (ownFits && ((ui.picks.length >= n.targets && n.targets < 2) || tgtFits)) for (const s of t.targets) targets.add(spotKey(s));
    if (tgtFits && (ui.owns.length >= n.owns || ownFits)) for (const s of t.owns) owns.add(spotKey(s));
  }
  return { targets, owns };
}

/** Starts or changes a mode; tapping the active card, helper or announce again cancels it. */
export function setMode(ui: WireUi, mode: Mode): WireUi {
  const same =
    ui.mode.type === mode.type &&
    (mode.type !== 'equip' || (ui.mode.type === 'equip' && ui.mode.id === mode.id)) &&
    (mode.type !== 'solo' || (ui.mode.type === 'solo' && ui.mode.wire === mode.wire));
  return { mode: same ? { type: 'guess' } : mode, picks: [], owns: [] };
}

/** Drops picks that no legal move can combine with the other list. */
function prune(ui: WireUi, tuples: Tuple[], keep: 'picks' | 'owns'): WireUi {
  if (keep === 'picks') {
    const owns = ui.owns.filter((o) => tuples.some((t) => subset(ui.picks, t.targets) && contains(t.owns, o)));
    return { ...ui, owns };
  }
  const picks = ui.picks.filter((p) => tuples.some((t) => subset(ui.owns, t.owns) && contains(t.targets, p)));
  return { ...ui, picks };
}

/**
 * Taps a wire: picks it as a target or as my own wire, or drops the pick when
 * it is tapped again. Once a move needs two targets and both are picked, a tap
 * on a third target is ignored instead of resetting them.
 */
export function tapSpot(ui: WireUi, legal: WireMove[], spot: Spot): WireUi {
  if (contains(ui.picks, spot)) return { ...ui, picks: ui.picks.filter((p) => !sameSpot(p, spot)) };
  if (contains(ui.owns, spot)) return { ...ui, owns: ui.owns.filter((p) => !sameSpot(p, spot)) };
  const ok = pickable(legal, ui);
  const tuples = tuplesOf(legal, ui);
  const n = needs(tuples);
  const key = spotKey(spot);
  if (ok.targets.has(key)) {
    const picks = ui.picks.length < n.targets ? [...ui.picks, spot] : [spot];
    return prune({ ...ui, picks }, tuples, 'picks');
  }
  if (ok.owns.has(key)) {
    const owns = ui.owns.length < n.owns ? [...ui.owns, spot] : [spot];
    return prune({ ...ui, owns }, tuples, 'owns');
  }
  // A wire that does not go with the current picks but is legal on its own starts over,
  // unless it would throw away a complete pair of targets.
  const fullTargets = n.targets >= 2 && ui.picks.length >= n.targets;
  if (!fullTargets && tuples.some((t) => contains(t.targets, spot))) return prune({ ...ui, picks: [spot] }, tuples, 'picks');
  if (tuples.some((t) => contains(t.owns, spot))) return prune({ ...ui, owns: [spot] }, tuples, 'owns');
  return ui;
}

/** The legal move the current picks add up to, or null while incomplete. */
export function readyMove(ui: WireUi, legal: WireMove[]): WireMove | null {
  if (ui.mode.type === 'solo') {
    const wire = ui.mode.wire;
    return legal.find((m) => m.kind === 'solo_cut' && m.wire === wire) ?? null;
  }
  const tuples = tuplesOf(legal, ui);
  const n = needs(tuples);
  if (ui.picks.length !== n.targets || ui.owns.length !== n.owns) return null;
  if (n.targets === 0 && n.owns === 0) return null;
  return tuples.find((t) => subset(ui.picks, t.targets) && subset(ui.owns, t.owns))?.move ?? null;
}

/** What the next tap is for, for the hint above the stands. */
export type Step = 'target' | 'own' | 'confirm';

export function nextStep(ui: WireUi, legal: WireMove[]): Step {
  const n = needs(tuplesOf(legal, ui));
  if (ui.picks.length < n.targets) return 'target';
  if (ui.owns.length < n.owns) return 'own';
  return 'confirm';
}

/** My own wires that cannot be named now (no legal move uses them): they are dimmed. */
export function dimmedOwn(view: WireView, ui: WireUi, legal: WireMove[]): Set<string> {
  const out = new Set<string>();
  if (view.active !== view.player || view.outcome) return out;
  const n = needs(tuplesOf(legal, ui));
  if (n.owns === 0) return out;
  const ok = pickable(legal, ui).owns;
  view.stands.forEach((row, stand) => {
    if (view.owners[stand] !== view.player) return;
    row.forEach((s, slot) => {
      const k = spotKey({ stand, slot });
      if (s.state !== 'cut' && !ok.has(k) && !contains(ui.owns, { stand, slot })) out.add(k);
    });
  });
  return out;
}

// ---- Texts (Polish) ----

export interface TextCtx {
  me: number;
  /** The seat that holds each stand. */
  owners: number[];
  name(seat: number): string;
  isBot(seat: number): boolean;
  equipment: WireEquipment[];
}

/** Past-tense verb with the feminine ending in brackets for people (bots are masculine). */
function did(ctx: TextCtx, seat: number, verb: string): string {
  return ctx.isBot(seat) ? verb : `${verb}(a)`;
}

/** `(stojak 2/2)` for a seat that holds more than one stand, else ''. */
function standNote(ctx: TextCtx, stand: number): string {
  const seat = ctx.owners[stand];
  const count = ctx.owners.filter((o) => o === seat).length;
  if (count < 2) return '';
  const index = ctx.owners.slice(0, stand + 1).filter((o) => o === seat).length;
  return ` (stojak ${index}/${count})`;
}

/** "3. kabel Ani"-style phrase; names are not declined, so people read "gracza Ola". */
function wireOf(ctx: TextCtx, s: Spot): string {
  const n = `${s.slot + 1}.`;
  const seat = ctx.owners[s.stand];
  const note = standNote(ctx, s.stand);
  if (seat === ctx.me) return `Twój ${n} kabel${note}`;
  if (ctx.isBot(seat)) return `${n} kabel Bota ${seat + 1}${note}`;
  return `${n} kabel gracza ${ctx.name(seat)}${note}`;
}

/** The actor's own wire `swój 2. kabel (stojak 1/2)`, or a place-less phrase when the spot is hidden from this seat. */
function ownOrHidden(ctx: TextCtx, s: Spot | null): string {
  return s ? ownOf(ctx, s) : 'jeden ze swoich kabli';
}

/** The actor's own wire: `swój 2. kabel (stojak 1/2)`. */
function ownOf(ctx: TextCtx, s: Spot): string {
  return `swój ${s.slot + 1}. kabel${standNote(ctx, s.stand)}`;
}

/** Two named own wires; the ones hidden from this seat are not placed. */
function ownPair(ctx: TextCtx, own: [Spot | null, Spot | null]): string {
  const [a, b] = own;
  if (a && b) return `${ownOf(ctx, a)} i ${ownOf(ctx, b)}`;
  const one = a ?? b;
  return one ? `${ownOf(ctx, one)} i drugi swój kabel` : 'dwa swoje kable';
}

function equipLabel(ctx: TextCtx, id: string): string {
  const eq = ctx.equipment.find((e) => e.id === id);
  return eq ? equipmentName(eq) : id;
}

export function spotText(ctx: TextCtx, s: Spot): string {
  return wireOf(ctx, s);
}

/** What I pick, in words, for the confirm button: `swój 2. kabel (stojak 1/2)`. */
export function ownText(ctx: TextCtx, s: Spot): string {
  return ownOf(ctx, s);
}

/** A failed guess normally leaves a token on the wire; say so when the pool of its value was empty. */
export const NO_TOKEN_TEXT = ' (nie położono żetonu: pula żetonów wartości tego kabla jest pusta, kabel zostaje zakryty)';

const noToken = (hit: boolean, no_token: boolean): string => (!hit && no_token ? NO_TOKEN_TEXT : '');

/** The result of a parity test in words: `jest parzysty`, `jest nieparzysty`, `nie ma numeru`, … */
export function parityWhat(ev: { modulus: number; residue: number | null }): string {
  if (ev.residue === null) return 'nie ma numeru';
  if (ev.modulus === 2) return ev.residue === 0 ? 'jest parzysty' : 'jest nieparzysty';
  return `daje resztę ${ev.residue} z dzielenia przez ${ev.modulus}`;
}

/** One log line, e.g. `Bot 2 wskazał 3. kabel gracza Ania, wybierając swój 1. kabel: 7 – trafienie`. */
export function logText(ev: WireLogEvent, ctx: TextCtx): string {
  const actor = 'actor' in ev ? ctx.name(ev.actor) : '';
  switch (ev.type) {
    case 'mark':
      return `${actor} ${did(ctx, ev.actor, 'oznaczył')} ${ownOf(ctx, ev.own)}: ${wireText(ev.wire)}`;
    case 'guess': {
      const named = ev.wire ? `: ${wireText(ev.wire)}` : '';
      return `${actor} ${did(ctx, ev.actor, 'wskazał')} ${wireOf(ctx, ev.target)}, wybierając ${ownOrHidden(ctx, ev.own)}${named} – ${ev.hit ? 'trafienie' : 'pudło'}${noToken(ev.hit, ev.no_token)}`;
    }
    case 'solo_cut':
      return `${actor} ${did(ctx, ev.actor, 'przeciął')} samodzielnie wszystkie kable ${wireText(ev.wire)} (${ev.count})`;
    case 'double_guess': {
      const named = ev.wires ? `: ${wireText(ev.wires[0])} lub ${wireText(ev.wires[1])}` : '';
      const result = ev.hit ? `trafienie${ev.cut ? ` (przecięto ${wireText(ev.cut)})` : ''}` : 'pudło';
      return `${actor} ${did(ctx, ev.actor, 'wskazał')} podwójnie ${wireOf(ctx, ev.target)}, wybierając ${ownPair(ctx, ev.own)}${named} – ${result}${noToken(ev.hit, ev.no_token)}`;
    }
    case 'double_detector': {
      const named = ev.wire ? `: ${wireText(ev.wire)}` : '';
      const result = ev.hit ? `trafienie${ev.cut ? ` (przecięto ${wireOf(ctx, ev.cut)})` : ''}` : 'pudło';
      return `${actor} ${did(ctx, ev.actor, 'użył')} podwójnego wykrywacza: ${wireOf(ctx, ev.a)} i ${wireOf(ctx, ev.b)}, wybierając ${ownOrHidden(ctx, ev.own)}${named} – ${result}${noToken(ev.hit, ev.no_token)}`;
    }
    case 'announce':
      return `${actor} ${did(ctx, ev.actor, 'ujawnił')} ${ownOf(ctx, ev.own)}: ${wireText(ev.wire)}`;
    case 'parity':
      return `${actor} ${did(ctx, ev.actor, 'użył')} karty „${equipLabel(ctx, ev.equipment)}”: ${wireOf(ctx, ev.target)} ${parityWhat(ev)}`;
    case 'compare': {
      const rel = ev.or_equal ? 'nie jest większy niż' : 'jest mniejszy niż';
      return `${actor} ${did(ctx, ev.actor, 'użył')} karty „${equipLabel(ctx, ev.equipment)}”: ${spotText(ctx, ev.a)} ${rel} ${spotText(ctx, ev.b)}? – ${ev.holds ? 'tak' : 'nie'}`;
    }
    case 'peek':
      return `${actor} ${did(ctx, ev.actor, 'zerknął')} (karta „${equipLabel(ctx, ev.equipment)}”) na ${wireOf(ctx, ev.target)}`;
    case 'swap':
      return `${actor} ${did(ctx, ev.actor, 'zamienił')} kable (karta „${equipLabel(ctx, ev.equipment)}”): ${spotText(ctx, ev.a)} ↔ ${spotText(ctx, ev.b)}`;
    case 'absorb':
      return `Karta „${equipLabel(ctx, ev.equipment)}” pochłonęła porażkę`;
    case 'declare':
      return `${actor} ${did(ctx, ev.actor, 'zadeklarował')} niebezpieczny kabel: ${wireOf(ctx, ev.target)} – ${ev.hit ? 'trafienie' : 'pudło'}${noToken(ev.hit, ev.no_token)}`;
    case 'mine':
      return `${actor} ${did(ctx, ev.actor, 'wskazał')} zaminowany ${wireOf(ctx, ev.target)}: ${wireText(ev.wire)} – wybuch, 2 porażki`;
    case 'roll':
      return `Kości: ${ev.dice[0]} + ${ev.dice[1]} – do przecięcia ${ev.value}`;
    case 'pass':
      return `${actor} ${did(ctx, ev.actor, 'spasował')}`;
    case 'no_taker':
      return `Nikt nie podjął się wartości ${ev.value} – porażka`;
    case 'bet':
      return `${actor} ${did(ctx, ev.actor, 'podwoił')} stawkę`;
    case 'free_guess':
      return `${actor} ${did(ctx, ev.actor, 'wykorzystał')} darmowy strzał`;
    case 'free_token':
      return `${actor} ${did(ctx, ev.actor, 'położył')} darmowy żeton na ${ownOf(ctx, ev.own)}: ${wireText(ev.wire)}`;
    case 'fuse':
      return 'Lont: runda bez cięcia – porażka';
    case 'ability':
      return `Zdarzenie (${ev.trigger === 'miss' ? 'pudło' : 'zamknięta wartość'}, ${actor}): ${ABILITY_TEXT[ev.ability]}${ev.target ? ` – ${wireOf(ctx, ev.target)}` : ''}`;
    case 'crossed':
      return `Zamieniły się miejscami: ${spotText(ctx, ev.a)} ↔ ${spotText(ctx, ev.b)}`;
    case 'stand_swap':
      return `Gracze zamienili się stojakami ${ev.a + 1} i ${ev.b + 1}`;
  }
}

export const ABILITY_TEXT: Record<WireAbility, string> = {
  peek: 'podejrzenie kabla',
  free_guess: 'darmowy strzał',
  extra_life: 'porażka cofnięta',
  free_token: 'darmowy żeton',
  lose_life: 'dodatkowa porażka',
  swap_adjacent: 'zamiana sąsiednich kabli',
  swap_stands: 'zamiana stojaków',
};

export const CAUSE_TEXT: Record<WireCause, string> = {
  failure_limit: 'Licznik porażek osiągnął limit.',
  hazard: 'Ujawniono niebezpieczny kabel.',
  turn_limit: 'Skończył się limit akcji.',
  stalemate: 'Nikt nie może już wykonać ruchu.',
  wrong_declaration: 'Błędnie zadeklarowano niebezpieczny kabel.',
  goal_impossible: 'Celu misji nie da się już osiągnąć.',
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
  if (view.active === ctx.me) return view.marking ? 'Twoja kolej: oznacz kabel' : 'Twoja kolej';
  const who = ctx.isBot(view.active) ? `Bot ${view.active + 1}` : ctx.name(view.active);
  return `Kolej: ${who}${view.marking ? ' (oznacza kabel)' : ''}`;
}

/** The small hint in the confirm pill (and its tooltip) while I build a move. */
export function stepHint(ui: WireUi, legal: WireMove[], equipment: WireEquipment[]): string {
  const step = nextStep(ui, legal);
  if (isMarking(legal)) return 'Oznacz jeden swój kabel: dotknij go.';
  const mode = ui.mode;
  const eq = mode.type === 'equip' ? equipment.find((e) => e.id === mode.id) : undefined;
  const card = eq ? `Karta „${equipmentName(eq)}”: ` : '';
  if (mode.type === 'announce') return 'Dotknij swojego kabla do ujawnienia.';
  if (mode.type === 'solo') return `Przetniesz wszystkie swoje kable ${wireText(mode.wire)}. Potwierdź.`;
  if (mode.type === 'detector') {
    if (step === 'target') return `Wykrywacz: dwa zakryte kable z jednego stojaka (${ui.picks.length}/2).`;
    if (step === 'own') return 'Teraz swój kabel: jego wartość to strzał.';
    return 'Potwierdź wybór.';
  }
  const plan = eq ? equipmentPlan(eq.effect) : null;
  if (plan === 'pair') return `${card}dwa zakryte kable (${ui.picks.length}/2).`;
  if (plan === 'target') return `${card}cudzy zakryty kabel.`;
  if (plan === 'double') {
    if (step === 'target') return `${card}cudzy zakryty kabel.`;
    if (step === 'own') return `${card}dwa swoje kable o różnych wartościach (${ui.owns.length}/2).`;
    return 'Potwierdź wybór.';
  }
  if (step === 'target') return 'Dotknij cudzego zakrytego kabla.';
  if (step === 'own') return 'Teraz swój kabel: jego wartość to strzał.';
  return 'Potwierdź wybór.';
}

/** Short Polish notes on the mission rules in effect, for the rules panel. */
export function ruleNotes(view: WireView): string[] {
  const wires = view.wires;
  const notes: string[] = [];
  const nums = wires.filter((w) => w.kind === 'number');
  if (nums.length) {
    const lo = Math.min(...nums.map((w) => w.value ?? Infinity));
    const hi = Math.max(...nums.map((w) => w.value ?? -Infinity));
    notes.push(`Kable numerowane ${lo}–${hi}, po ${nums[0].copies} z każdego numeru (stojaki są posortowane rosnąco).`);
  }
  const hazards = wires.filter((w) => w.kind === 'hazard');
  if (hazards.length) notes.push(`Niebezpieczne kable (!) kończą grę przegraną, gdy zostaną ujawnione: ${hazards.length}.`);
  const neutral = wires.filter((w) => w.kind === 'neutral');
  if (neutral.length) notes.push(`Kable neutralne (○) nie mają numeru, ale też trzeba je przeciąć: ${neutral.length} rodzaje.`);
  if (!view.toggles.solo_cut) notes.push('Samodzielne cięcie jest wyłączone.');
  if (!view.toggles.public_claims) notes.push('Wartość nazwana w nieudanym wskazaniu pozostaje tajna.');
  if (view.rules.hidden_tokens) notes.push('Nieudane wskazanie nie zostawia znacznika.');
  if (view.rules.communication) notes.push('Każdy gracz może raz ujawnić jeden swój kabel.');
  if (!view.rules.setup_marks) notes.push('Bez oznaczania kabli na starcie.');
  if (!view.rules.helpers) notes.push('Bez kart pomocników.');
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
