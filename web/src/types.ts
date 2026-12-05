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

export interface RoomInfo {
  room: string;
  ruleset: string;
  sides: Sides;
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
  | { type: 'game_over'; scores: ScoreBreakdown[]; winners: number[] }
  | { type: 'error'; code: string; message: string };

export type ClientMsg =
  | { type: 'join'; room: string; token?: string | null; name?: string | null }
  | { type: 'start' }
  | { type: 'act'; move: Move };
