// Types of docs/mission-protocol.md (mission WebSocket and REST contract).

export type MissionPhase = 'setup' | 'playing' | 'won' | 'lost';
export type ActionType = 'safe_cut' | 'risky_cut' | 'equipment';

export interface MissionPlayer {
  name: string;
  voiceNotes: string;
  seat: number;
  wiresLeft: number;
}

export interface PendingAction {
  kind: 'inquiry' | 'declare';
  player: string;
  actionType?: ActionType;
  targetPlayer?: string;
  wireValue?: string;
}

export interface MissionState {
  code: string;
  players: MissionPlayer[];
  pool: Record<string, number>;
  mistakes: number;
  mistakesLimit: number;
  pendingAction: PendingAction | null;
  turn: number;
  phase: MissionPhase;
  log: string[];
}

export interface ToolOutput {
  ok: boolean;
  message: string;
  events: string[];
}

export type MissionServerMsg =
  | { type: 'state'; state: MissionState; summary: string }
  | { type: 'play'; event: string; seq: number }
  | { type: 'tool_result'; call_id: string; output: ToolOutput; summary: string }
  | { type: 'error'; message: string };

export interface MissionSetup {
  wiresPerPlayer?: number;
  mistakesLimit?: number;
  pool?: Record<string, number>;
}

export type MissionClientMsg =
  | { type: 'tool_call'; call_id: string; name: string; arguments: Record<string, unknown> }
  | { type: 'adjust_wires'; player: string; delta: number }
  | { type: 'adjust_pool'; value: string; delta: number }
  | { type: 'adjust_mistakes'; delta: number }
  | { type: 'trigger'; event: string }
  | { type: 'reset'; setup: MissionSetup };

export type MissionRole = 'tv' | 'controller';
