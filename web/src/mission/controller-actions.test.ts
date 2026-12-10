import { describe, expect, it } from 'vitest';
import {
  adjustMistakes, adjustPool, adjustWires, clampInt, missionLinks, parsePlayers, poolKeys,
  setupMessages, simDeclare, simInquiry, simResolve, toolCall, trigger,
} from './controller-actions';

describe('controller actions', () => {
  it('builds tool calls with unique ids', () => {
    const a = toolCall('trigger_custom_event', { eventKey: 'x' });
    const b = toolCall('trigger_custom_event', { eventKey: 'x' });
    expect(a).toMatchObject({ type: 'tool_call', name: 'trigger_custom_event', arguments: { eventKey: 'x' } });
    expect((a as { call_id: string }).call_id).not.toBe((b as { call_id: string }).call_id);
  });

  it('parses players per line and pairs voice notes', () => {
    expect(parsePlayers('Ala\n\n Bartek ', 'niski głos\n\nszybko mówi')).toEqual([
      { name: 'Ala', voiceNotes: 'niski głos' },
      { name: 'Bartek', voiceNotes: 'szybko mówi' },
    ]);
  });

  it('setup sends reset then register_players', () => {
    const m = setupMessages({ names: 'Ala\nBartek', notes: '', wiresPerPlayer: 8, mistakesLimit: 3 });
    expect(m[0]).toEqual({ type: 'reset', setup: { wiresPerPlayer: 8, mistakesLimit: 3 } });
    expect(m[1]).toMatchObject({
      name: 'register_players',
      arguments: { players: [{ name: 'Ala', voiceNotes: '' }, { name: 'Bartek', voiceNotes: '' }] },
    });
  });

  it('clamps numbers', () => {
    expect(clampInt(99, 1, 30, 10)).toBe(30);
    expect(clampInt(NaN, 1, 30, 10)).toBe(10);
  });

  it('builds corrections and triggers', () => {
    expect(adjustWires('Ala', -1)).toEqual({ type: 'adjust_wires', player: 'Ala', delta: -1 });
    expect(adjustPool('5', 1)).toEqual({ type: 'adjust_pool', value: '5', delta: 1 });
    expect(adjustMistakes(1)).toEqual({ type: 'adjust_mistakes', delta: 1 });
    expect(trigger('victory')).toEqual({ type: 'trigger', event: 'victory' });
  });

  it('builds simulator calls', () => {
    expect(simInquiry('Ala', 'Bartek', '5')).toMatchObject({
      name: 'register_inquiry',
      arguments: { asker: 'Ala', targetPlayer: 'Bartek', wireValue: '5' },
    });
    expect(simDeclare('Ala', 'risky_cut', '7')).toMatchObject({
      name: 'declare_action',
      arguments: { player: 'Ala', actionType: 'risky_cut', targetValue: '7' },
    });
    expect(simDeclare('Ala', 'equipment')).toMatchObject({ arguments: { player: 'Ala', actionType: 'equipment' } });
    expect(simResolve(false)).toMatchObject({ name: 'resolve_turn', arguments: { success: false } });
  });

  it('orders pool keys numerically with red last', () => {
    expect(poolKeys({ red: 1, '10': 4, '2': 4, '1': 4 })).toEqual(['1', '2', '10', 'red']);
  });

  it('builds links', () => {
    expect(missionLinks('http://h', 'AB 1').tv).toBe('http://h/mission/tv?code=AB%201');
  });
});
