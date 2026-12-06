// Wire types of the boardgame-server protocol (docs/protocol.md) and of the
// civ-draft rules data (crates/civ-draft/data/*.json).

export type Category =
  | 'raw'
  | 'manufactured'
  | 'civilian'
  | 'commercial'
  | 'military'
  | 'scientific'
  | 'guild';

/** A resource name of crates/civ-draft/data/resources.json, e.g. 'wood' or 'coin'. */
export type ResourceKey = string;

export interface ResourceRegistry {
  /** In registry order; exactly one entry is the currency ('coin'). */
  resources: Record<ResourceKey, { kind: 'currency' | 'raw' | 'manufactured' }>;
  /** Science symbol names, e.g. 'compass'. */
  symbols: string[];
}

/** Sparse map of resource name to amount, coins included: {coin: 1, wood: 2}; free is {}. */
export type Cost = Partial<Record<ResourceKey, number>>;

/** One alternative of a `produce` effect: resource name to amount. */
export type Bundle = Record<ResourceKey, number>;

/**
 * A tagged effect. Names, not ids: `produce` has `options: Bundle[]` and an
 * optional `tradeable` (only written when false), `science` a `symbol` name,
 * `trade_discount` a list of resource names.
 */
export interface Effect {
  type: string;
  [field: string]: unknown;
}

export interface CardDef {
  id: number;
  key: string;
  age: number;
  min_players: number[];
  category: Category;
  cost: Cost;
  chain_to: number[];
  effects: Effect[];
}

export interface StageDef {
  cost: Cost;
  effects: Effect[];
}

export interface WonderDef {
  id: number;
  key: string;
  /** Resource name the board produces. */
  resource: ResourceKey;
  sides: { side: string; stages: StageDef[] }[];
}

// ---- REST ----

export type Sides = 'A' | 'B' | 'random';

export interface SeatInfo {
  seat: number;
  kind: 'human' | 'bot';
  taken: boolean;
  connected: boolean;
  name: string | null;
}

/** Game ids the client has a UI for (`GET /api/games`). */
export type GameId = 'civ-draft' | 'wire-coop';

export interface RoomInfo {
  room: string;
  /** Game id; absent only on servers older than the multi-game protocol (then civ-draft). */
  game?: string;
  ruleset?: string;
  /** civ-draft rooms only. */
  sides?: Sides;
  /** wire-coop rooms only: the public settings (never the seed). */
  config?: WireConfig;
  status: 'lobby' | 'playing' | 'over';
  host: number | null;
  seats: SeatInfo[];
}

// ---- Moves ----

export type Move =
  | { kind: 'build'; card: number; pay: 'trade' | 'chain' | 'free'; left: number; right: number }
  | { kind: 'wonder'; card: number; left: number; right: number }
  | { kind: 'discard'; card: number }
  | { kind: 'build_discard'; card: number };

/** A legal move with its total coin cost. */
export type LegalMove = Move & { coins: number };

// ---- State ----

export type Phase = 'Draft' | 'SeventhCard' | 'DiscardBuild' | 'Over';

export interface PublicPlayer {
  wonder: number;
  side: number;
  stages_built: number;
  coins: number;
  built: number[];
  hand_size: number;
  military_victories: number;
  defeats: number;
  free_build_used_age: number;
}

export interface View {
  player: number;
  num_players: number;
  age: number;
  turn: number;
  phase: Phase;
  to_act: number[];
  hand: number[];
  players: PublicPlayer[];
  discard_count: number;
  discard: number[] | null;
  pending_discard_builds: number[];
  seventh_players: number[];
  seventh_done: boolean;
}

export interface StateMsg {
  type: 'state';
  step: number;
  view: View;
  legal: LegalMove[];
  waiting: number[];
  chosen: Move | null;
}

export interface ScoreBreakdown {
  military: number;
  treasury: number;
  wonder: number;
  civilian: number;
  commercial: number;
  guilds: number;
  science: number;
  total: number;
}

export type ServerMsg =
  | { type: 'joined'; room: string; seat: number; token: string }
  | ({ type: 'room' } & RoomInfo)
  | StateMsg
  | WireStateMsg
  | { type: 'game_over'; scores: ScoreBreakdown[]; winners: number[] }
  | WireGameOverMsg
  | { type: 'error'; code: string; message: string };

export type ClientMsg =
  | { type: 'join'; room: string; token?: string | null; name?: string | null }
  | { type: 'start' }
  | { type: 'act'; move: Move | WireMove };

// ---- GET /api/games ----

export interface SeatRange {
  min: number;
  max: number;
}

export interface MissionInfo {
  id: string;
  description: string;
  players: SeatRange;
}

export interface EquipmentInfo {
  id: string;
  description: string;
  uses: number;
  effect: EquipmentEffect;
}

export interface GameInfo {
  id: string;
  name: string;
  players: SeatRange;
  options: {
    sides?: string[];
    default_mission?: string;
    missions?: MissionInfo[];
    equipment?: EquipmentInfo[];
  };
}

// ---- wire-coop ----

/** A wire type key: `number:5`, `hazard:6.5` or `neutral:6.25` (kind, colon, sort position). */
export type WireKey = string;

export interface WireConfig {
  mission: string;
  equipment: string[];
}

export interface WireDef {
  key: WireKey;
  kind: string;
  value: number | null;
  copies: number;
  nameable: boolean;
  ends_game_on_cut: boolean;
}

export interface EquipmentEffect {
  type: string;
  modulus?: number;
  or_equal?: boolean;
}

export interface WireEquipment {
  id: string;
  description: string;
  uses: number;
  uses_left: number;
  effect: EquipmentEffect;
}

export type SlotState = 'hidden' | 'marked' | 'cut';

export interface WireSlot {
  state: SlotState;
  /** The wire type, or null for another seat's face-down wire. */
  wire: WireKey | null;
}

export interface Spot {
  seat: number;
  slot: number;
}

export type WireCause = 'failure_limit' | 'hazard' | 'turn_limit' | 'stalemate';

export type WireOutcome = { result: 'won' } | { result: 'lost'; cause: WireCause };

export type WireLogEvent = { n: number } & (
  | { type: 'guess'; actor: number; target: number; slot: number; wire: WireKey | null; hit: boolean }
  | { type: 'solo_cut'; actor: number; wire: WireKey; count: number }
  | {
      type: 'double_guess';
      actor: number;
      target: number;
      slot: number;
      wires: [WireKey, WireKey] | null;
      hit: boolean;
      cut: WireKey | null;
    }
  | { type: 'announce'; actor: number; slot: number; wire: WireKey }
  | {
      type: 'parity';
      actor: number;
      equipment: string;
      target: number;
      slot: number;
      modulus: number;
      residue: number | null;
    }
  | { type: 'compare'; actor: number; equipment: string; a: Spot; b: Spot; or_equal: boolean; holds: boolean }
  | { type: 'peek'; actor: number; equipment: string; target: number; slot: number }
  | { type: 'swap'; actor: number; equipment: string; a: Spot; b: Spot }
  | { type: 'absorb'; equipment: string }
);

export interface WireView {
  player: number;
  mission: string;
  turn: number;
  active: number | null;
  failures: number;
  failure_limit: number;
  outcome: WireOutcome | null;
  toggles: { solo_cut: boolean; public_claims: boolean };
  rules: {
    hidden_tokens: boolean;
    sequence: WireKey[][];
    turn_limit: number | null;
    communication: boolean;
  };
  wires: WireDef[];
  equipment: WireEquipment[];
  announced: boolean[];
  rows: WireSlot[][];
  log: WireLogEvent[];
  log_len: number;
}

/** A legal move of the receiving seat (flat objects, see docs/protocol.md). */
export type WireMove =
  | { kind: 'guess'; target: number; slot: number; wire: WireKey }
  | { kind: 'solo_cut'; wire: WireKey }
  | { kind: 'double_guess'; equipment: string; target: number; slot: number; wire: WireKey; other: WireKey }
  | { kind: 'announce'; slot: number }
  | { kind: 'reveal_parity'; equipment: string; target: number; slot: number }
  | { kind: 'compare'; equipment: string; a: Spot; b: Spot }
  | { kind: 'swap_wires'; equipment: string; a: Spot; b: Spot }
  | { kind: 'peek'; equipment: string; target: number; slot: number };

export interface WireStateMsg {
  type: 'state';
  step: number;
  view: WireView;
  legal: WireMove[];
  waiting: number[];
  chosen: null;
}

export interface WireGameOverMsg {
  type: 'game_over';
  outcome: WireOutcome;
  won: boolean;
  scores: number[];
  winners: number[];
}

/** Tells the two `state` shapes apart: only wire-coop views have a mission. */
export function isWireState(msg: StateMsg | WireStateMsg): msg is WireStateMsg {
  return 'mission' in msg.view;
}
