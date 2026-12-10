// Pure helpers of the mission controller: build the contract messages (docs/mission-protocol.md).

import type { ActionType, MissionClientMsg, MissionSetup } from './protocol';

export type ToolName =
  | 'register_players'
  | 'declare_action'
  | 'register_inquiry'
  | 'resolve_turn'
  | 'trigger_custom_event';

let callSeq = 0;

/** Unique call id for a tool call made by the controller UI. */
export function nextCallId(prefix = 'ui'): string {
  callSeq += 1;
  return `${prefix}-${callSeq}`;
}

export function toolCall(name: ToolName, args: Record<string, unknown>, callId = nextCallId()): MissionClientMsg {
  return { type: 'tool_call', call_id: callId, name, arguments: args };
}

export interface SetupForm {
  names: string;
  notes: string;
  wiresPerPlayer: number;
  mistakesLimit: number;
}

/** One name per line; voice notes come from the same line of the notes field. Empty names are dropped. */
export function parsePlayers(names: string, notes: string): { name: string; voiceNotes: string }[] {
  const v = notes.split('\n');
  const out: { name: string; voiceNotes: string }[] = [];
  names.split('\n').forEach((raw, i) => {
    const name = raw.trim();
    if (name) out.push({ name, voiceNotes: (v[i] ?? '').trim() });
  });
  return out;
}

export function clampInt(v: number, min: number, max: number, fallback: number): number {
  if (!Number.isFinite(v)) return fallback;
  return Math.min(max, Math.max(min, Math.round(v)));
}

/** Reset with the setup, then register the players. */
export function setupMessages(f: SetupForm): MissionClientMsg[] {
  const setup: MissionSetup = {
    wiresPerPlayer: clampInt(f.wiresPerPlayer, 1, 30, 10),
    mistakesLimit: clampInt(f.mistakesLimit, 1, 20, 4),
  };
  return [{ type: 'reset', setup }, toolCall('register_players', { players: parsePlayers(f.names, f.notes) })];
}

export const adjustWires = (player: string, delta: number): MissionClientMsg => ({ type: 'adjust_wires', player, delta });
export const adjustPool = (value: string, delta: number): MissionClientMsg => ({ type: 'adjust_pool', value, delta });
export const adjustMistakes = (delta: number): MissionClientMsg => ({ type: 'adjust_mistakes', delta });
export const trigger = (event: string): MissionClientMsg => ({ type: 'trigger', event });

export const simInquiry = (asker: string, targetPlayer: string, wireValue: string): MissionClientMsg =>
  toolCall('register_inquiry', { asker, targetPlayer, wireValue });

export const simDeclare = (player: string, actionType: ActionType, targetValue?: string): MissionClientMsg =>
  toolCall('declare_action', targetValue ? { player, actionType, targetValue } : { player, actionType });

export const simResolve = (success: boolean): MissionClientMsg => toolCall('resolve_turn', { success });

/** Pool keys in display order: 1..12, then the rest (e.g. "red"). */
export function poolKeys(pool: Record<string, number>): string[] {
  const num = (k: string) => (/^\d+$/.test(k) ? Number(k) : Infinity);
  return Object.keys(pool).sort((a, b) => {
    const d = num(a) - num(b);
    return Number.isNaN(d) || d === 0 ? a.localeCompare(b) : d;
  });
}

export function poolLabel(key: string): string {
  return key === 'red' ? 'czerwony' : key;
}

export function missionLinks(origin: string, code: string): { tv: string; controller: string } {
  const q = `?code=${encodeURIComponent(code)}`;
  return { tv: `${origin}/mission/tv${q}`, controller: `${origin}/mission/controller${q}` };
}
