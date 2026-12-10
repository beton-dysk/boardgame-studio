// Pure parsing of OpenAI Realtime data-channel events (no DOM, no network).

export interface ToolCallRequest {
  callId: string;
  name: string;
  args: Record<string, unknown>;
}

export type ParsedEvent =
  | { kind: 'tool_calls'; calls: ToolCallRequest[] }
  | { kind: 'transcript'; text: string }
  | { kind: 'error'; message: string }
  | { kind: 'other' };

function parseArgs(raw: unknown): Record<string, unknown> {
  if (raw && typeof raw === 'object') return raw as Record<string, unknown>;
  if (typeof raw !== 'string' || !raw.trim()) return {};
  try {
    const v: unknown = JSON.parse(raw);
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

function toCall(o: Record<string, unknown>): ToolCallRequest | null {
  if (typeof o.call_id !== 'string' || typeof o.name !== 'string' || !o.call_id || !o.name) return null;
  return { callId: o.call_id, name: o.name, args: parseArgs(o.arguments) };
}

/**
 * Parse one data-channel message. `seen` holds call ids already forwarded, so a call announced by
 * both `response.function_call_arguments.done` and `response.done` is handled once.
 */
export function parseRealtimeEvent(data: unknown, seen: Set<string>): ParsedEvent {
  let ev: Record<string, unknown>;
  try {
    const v = typeof data === 'string' ? (JSON.parse(data) as unknown) : data;
    if (!v || typeof v !== 'object') return { kind: 'other' };
    ev = v as Record<string, unknown>;
  } catch {
    return { kind: 'other' };
  }
  const fresh = (c: ToolCallRequest | null): c is ToolCallRequest => {
    if (!c || seen.has(c.callId)) return false;
    seen.add(c.callId);
    return true;
  };
  switch (ev.type) {
    case 'response.function_call_arguments.done': {
      const c = toCall(ev);
      return fresh(c) ? { kind: 'tool_calls', calls: [c] } : { kind: 'other' };
    }
    case 'response.done': {
      const out = (ev.response as { output?: unknown } | undefined)?.output;
      if (!Array.isArray(out)) return { kind: 'other' };
      const calls = out
        .filter((i): i is Record<string, unknown> => !!i && typeof i === 'object' && (i as { type?: unknown }).type === 'function_call')
        .map(toCall)
        .filter(fresh);
      return calls.length ? { kind: 'tool_calls', calls } : { kind: 'other' };
    }
    case 'conversation.item.input_audio_transcription.completed': {
      const text = typeof ev.transcript === 'string' ? ev.transcript.trim() : '';
      return text ? { kind: 'transcript', text } : { kind: 'other' };
    }
    case 'error': {
      const m = (ev.error as { message?: unknown } | undefined)?.message;
      return { kind: 'error', message: typeof m === 'string' ? m : 'Błąd Realtime API' };
    }
    default:
      return { kind: 'other' };
  }
}

/** Client event returning a tool result to the model without requesting a response. */
export function functionCallOutput(callId: string, output: unknown): object {
  return {
    type: 'conversation.item.create',
    item: { type: 'function_call_output', call_id: callId, output: JSON.stringify(output) },
  };
}

export function sessionUpdate(instructions: string, summary: string): object {
  return {
    type: 'session.update',
    session: { type: 'realtime', instructions: `${instructions}\n\nAKTUALNY STAN:\n${summary}` },
  };
}
