// Microphone bridge of the controller. The controller only talks to this interface;
// the OpenAI Realtime implementation lives in realtime.ts (`createMicBridge`).

import type { MissionClientMsg, MissionServerMsg } from './protocol';

export type MicStatus = 'idle' | 'connecting' | 'listening' | 'paused' | 'error';

export interface MicBridge {
  /** Mint a token, open the microphone and connect to the Realtime API. */
  start(): Promise<void>;
  /** Disable the microphone track (silence for the VAD, no cost). */
  pause(): void;
  resume(): void;
  /** Close the connection and release the microphone. */
  stop(): void;
  /** Feed every server message of the mission socket (state, tool_result). */
  handleServerMessage(msg: MissionServerMsg): void;
  /** Subscribe to status changes; `detail` carries a Polish message for errors. */
  onStatus(cb: (status: MicStatus, detail?: string) => void): void;
  /** Subscribe to completed input transcriptions. */
  onTranscript(cb: (text: string) => void): void;
}

export interface MicBridgeOptions {
  /** Forward a message to the mission WebSocket; returns false when it is not connected. */
  send: (msg: MissionClientMsg) => boolean;
}
