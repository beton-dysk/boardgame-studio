import { describe, expect, it } from 'vitest';
import { functionCallOutput, parseRealtimeEvent, sessionUpdate } from './realtime-events';

const argsDone = {
  type: 'response.function_call_arguments.done',
  event_id: 'event_1',
  item_id: 'item_1',
  call_id: 'call_abc',
  name: 'register_inquiry',
  arguments: '{"asker":"Ala","targetPlayer":"Bartek","wireValue":"5"}',
};
const responseDone = {
  type: 'response.done',
  response: {
    output: [
      { type: 'message', content: [] },
      { type: 'function_call', name: 'register_inquiry', call_id: 'call_abc', arguments: '{"asker":"Ala"}' },
      { type: 'function_call', name: 'resolve_turn', call_id: 'call_def', arguments: '{"success":true}' },
    ],
  },
};

describe('parseRealtimeEvent', () => {
  it('parses function_call_arguments.done', () => {
    const r = parseRealtimeEvent(JSON.stringify(argsDone), new Set());
    expect(r).toEqual({
      kind: 'tool_calls',
      calls: [{ callId: 'call_abc', name: 'register_inquiry', args: { asker: 'Ala', targetPlayer: 'Bartek', wireValue: '5' } }],
    });
  });

  it('parses function_call items in response.done', () => {
    const r = parseRealtimeEvent(responseDone, new Set());
    expect(r.kind).toBe('tool_calls');
    if (r.kind === 'tool_calls') expect(r.calls.map((c) => c.callId)).toEqual(['call_abc', 'call_def']);
  });

  it('dedupes by call_id across both event kinds', () => {
    const seen = new Set<string>();
    expect(parseRealtimeEvent(argsDone, seen).kind).toBe('tool_calls');
    expect(parseRealtimeEvent(argsDone, seen).kind).toBe('other');
    const r = parseRealtimeEvent(responseDone, seen);
    expect(r.kind === 'tool_calls' && r.calls.map((c) => c.callId)).toEqual(['call_def']);
  });

  it('tolerates malformed arguments and input', () => {
    const r = parseRealtimeEvent({ ...argsDone, call_id: 'x', arguments: '{oops' }, new Set());
    expect(r).toEqual({ kind: 'tool_calls', calls: [{ callId: 'x', name: 'register_inquiry', args: {} }] });
    expect(parseRealtimeEvent('not json', new Set()).kind).toBe('other');
  });

  it('parses input transcription', () => {
    const r = parseRealtimeEvent(
      { type: 'conversation.item.input_audio_transcription.completed', item_id: 'i', transcript: ' Ala pyta o piątkę \n' },
      new Set(),
    );
    expect(r).toEqual({ kind: 'transcript', text: 'Ala pyta o piątkę' });
  });

  it('parses errors and ignores other events', () => {
    expect(parseRealtimeEvent({ type: 'error', error: { message: 'boom' } }, new Set())).toEqual({ kind: 'error', message: 'boom' });
    expect(parseRealtimeEvent({ type: 'session.updated' }, new Set()).kind).toBe('other');
  });
});

describe('client events', () => {
  it('builds function_call_output without response.create', () => {
    const e = functionCallOutput('c1', { ok: true }) as { type: string; item: { call_id: string; output: string } };
    expect(e.type).toBe('conversation.item.create');
    expect(JSON.parse(e.item.output)).toEqual({ ok: true });
  });

  it('builds session.update with the state', () => {
    const e = sessionUpdate('Instr', 'Tura 1.') as { session: { instructions: string } };
    expect(e.session.instructions).toBe('Instr\n\nAKTUALNY STAN:\nTura 1.');
  });
});
