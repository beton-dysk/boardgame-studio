// MicBridge on top of the OpenAI Realtime API (WebRTC, listen-only, text output).

import type { MicBridge, MicBridgeOptions, MicStatus } from './mic';
import type { MissionServerMsg } from './protocol';
import { functionCallOutput, parseRealtimeEvent, sessionUpdate } from './realtime-events';

const CALLS_URL = 'https://api.openai.com/v1/realtime/calls';
const NO_KEY_TEXT = 'Brak klucza OpenAI – tryb testowy';
const SESSION_DEBOUNCE_MS = 500;

export function createMicBridge(opts: MicBridgeOptions): MicBridge {
  let statusCb: (s: MicStatus, d?: string) => void = () => {};
  let transcriptCb: (t: string) => void = () => {};
  let pc: RTCPeerConnection | null = null;
  let dc: RTCDataChannel | null = null;
  let stream: MediaStream | null = null;
  let instructions = '';
  let summary = '';
  let seen = new Set<string>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let generation = 0; // invalidates a start() that was stopped meanwhile

  const status = (s: MicStatus, d?: string) => statusCb(s, d);

  function sendEvent(ev: object): void {
    if (dc?.readyState === 'open') dc.send(JSON.stringify(ev));
  }

  function scheduleSessionUpdate(): void {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      if (instructions) sendEvent(sessionUpdate(instructions, summary));
    }, SESSION_DEBOUNCE_MS);
  }

  function teardown(): void {
    generation++;
    if (timer) clearTimeout(timer);
    timer = null;
    dc?.close();
    pc?.close();
    stream?.getTracks().forEach((t) => t.stop());
    dc = null;
    pc = null;
    stream = null;
    seen = new Set();
  }

  function onChannelMessage(data: unknown): void {
    const ev = parseRealtimeEvent(data, seen);
    if (ev.kind === 'tool_calls') {
      for (const c of ev.calls) opts.send({ type: 'tool_call', call_id: c.callId, name: c.name, arguments: c.args });
    } else if (ev.kind === 'transcript') {
      transcriptCb(ev.text);
    } else if (ev.kind === 'error') {
      status('error', ev.message);
    }
  }

  async function start(): Promise<void> {
    teardown();
    const gen = generation;
    status('connecting');
    try {
      const tokenRes = await fetch('/api/mission/realtime/token', { method: 'POST', credentials: 'same-origin' });
      if (tokenRes.status === 503) return status('error', NO_KEY_TEXT);
      if (!tokenRes.ok) return status('error', `Nie udało się pobrać tokenu (HTTP ${tokenRes.status}).`);
      const token = ((await tokenRes.json()) as { value: string }).value;
      const cfgRes = await fetch('/api/mission/realtime/config', { credentials: 'same-origin' });
      if (cfgRes.ok) instructions = ((await cfgRes.json()) as { instructions: string }).instructions;

      const media = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true },
      });
      if (gen !== generation) return media.getTracks().forEach((t) => t.stop());
      stream = media;

      const conn = new RTCPeerConnection();
      pc = conn;
      for (const t of media.getAudioTracks()) conn.addTrack(t, media); // no remote audio playback
      const channel = conn.createDataChannel('oai-events');
      dc = channel;
      channel.onopen = () => {
        status('listening');
        scheduleSessionUpdate();
      };
      channel.onmessage = (e) => onChannelMessage(e.data);
      channel.onclose = () => {
        if (dc === channel) status('idle');
      };
      conn.onconnectionstatechange = () => {
        if (pc === conn && (conn.connectionState === 'failed' || conn.connectionState === 'disconnected')) {
          status('error', 'Połączenie z Realtime API zostało przerwane.');
        }
      };

      const offer = await conn.createOffer();
      await conn.setLocalDescription(offer);
      const sdpRes = await fetch(CALLS_URL, {
        method: 'POST',
        body: offer.sdp,
        headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/sdp' },
      });
      if (!sdpRes.ok) throw new Error(`Realtime API: HTTP ${sdpRes.status}`);
      const answer = await sdpRes.text();
      if (gen !== generation) return;
      await conn.setRemoteDescription({ type: 'answer', sdp: answer });
    } catch (e) {
      if (gen !== generation) return;
      teardown();
      const denied = e instanceof DOMException && e.name === 'NotAllowedError';
      status('error', denied ? 'Brak zgody na mikrofon.' : e instanceof Error ? e.message : String(e));
    }
  }

  return {
    start,
    pause() {
      if (!stream) return;
      stream.getAudioTracks().forEach((t) => (t.enabled = false));
      status('paused');
    },
    resume() {
      if (!stream) return;
      stream.getAudioTracks().forEach((t) => (t.enabled = true));
      status('listening');
    },
    stop() {
      teardown();
      status('idle');
    },
    handleServerMessage(m: MissionServerMsg) {
      if (m.type === 'state') {
        summary = m.summary;
        scheduleSessionUpdate();
      } else if (m.type === 'tool_result') {
        summary = m.summary;
        sendEvent(functionCallOutput(m.call_id, m.output)); // deliberately no response.create
        scheduleSessionUpdate();
      }
    },
    onStatus(cb) {
      statusCb = cb;
    },
    onTranscript(cb) {
      transcriptCb = cb;
    },
  };
}
