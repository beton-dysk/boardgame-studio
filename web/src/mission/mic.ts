// Microphone bridge of the controller. The controller only talks to this interface;
// the realtime implementation (task t5) replaces `createMicBridge`.

export type MicStatus = 'idle' | 'connecting' | 'listening' | 'paused' | 'error';

export interface MicBridge {
  start(): Promise<void>;
  stop(): void;
  /** Subscribe to status changes; `detail` carries a Polish message for errors. */
  onStatus(cb: (status: MicStatus, detail?: string) => void): void;
}

/** Stub: reports that the microphone is not wired up yet. */
export function createMicBridge(): MicBridge {
  let cb: (status: MicStatus, detail?: string) => void = () => {};
  return {
    async start() {
      cb('error', 'Mikrofon nie jest jeszcze podłączony.');
    },
    stop() {
      cb('paused');
    },
    onStatus(fn) {
      cb = fn;
    },
  };
}
