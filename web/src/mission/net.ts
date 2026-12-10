// Reconnecting WebSocket client of /api/mission/ws.

import type { MissionClientMsg, MissionRole, MissionServerMsg } from './protocol';

export interface MissionSocketHandlers {
  onMessage: (msg: MissionServerMsg) => void;
  onStatus?: (connected: boolean) => void;
}

export class MissionSocket {
  private ws: WebSocket | null = null;
  private closed = false;
  private retry = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly code: string,
    private readonly role: MissionRole,
    private readonly handlers: MissionSocketHandlers,
  ) {}

  open(): void {
    this.closed = false;
    this.connect();
  }

  private connect(): void {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const q = `code=${encodeURIComponent(this.code)}&role=${this.role}`;
    const ws = new WebSocket(`${proto}//${location.host}/api/mission/ws?${q}`);
    this.ws = ws;
    ws.onopen = () => {
      this.retry = 0;
      this.handlers.onStatus?.(true);
    };
    ws.onmessage = (ev) => {
      try {
        this.handlers.onMessage(JSON.parse(String(ev.data)) as MissionServerMsg);
      } catch {
        /* ignore malformed frames */
      }
    };
    ws.onclose = () => {
      if (this.ws === ws) this.ws = null;
      this.handlers.onStatus?.(false);
      if (this.closed) return;
      const delay = Math.min(5000, 500 * 2 ** this.retry++);
      this.timer = setTimeout(() => this.connect(), delay);
    };
  }

  send(msg: MissionClientMsg): boolean {
    if (this.ws?.readyState !== WebSocket.OPEN) return false;
    this.ws.send(JSON.stringify(msg));
    return true;
  }

  close(): void {
    this.closed = true;
    if (this.timer) clearTimeout(this.timer);
    this.ws?.close();
  }
}
