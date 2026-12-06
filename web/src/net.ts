// REST and WebSocket client of the boardgame-server (docs/protocol.md).

import type { ClientMsg, GameInfo, RoomInfo, ServerMsg, Sides, WireConfig } from './types';

export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, { headers: { 'content-type': 'application/json' }, ...init });
  const body = await res.json().catch(() => null);
  if (!res.ok) throw new ApiError(body?.code ?? 'http_error', body?.message ?? `HTTP ${res.status}`);
  return body as T;
}

export type CreateRoomReq =
  | { game: 'civ-draft'; seats: number; bots: number[]; sides: Sides }
  | { game: 'wire-coop'; seats: number; bots: number[]; config: WireConfig };

export function createRoom(req: CreateRoomReq): Promise<RoomInfo> {
  return api('/api/rooms', { method: 'POST', body: JSON.stringify(req) });
}

/** The games a room can be created for, with their options. */
export async function listGames(): Promise<GameInfo[]> {
  const body = await api<{ games: GameInfo[] }>('/api/games');
  return body.games;
}

export function getRoom(code: string): Promise<RoomInfo> {
  return api(`/api/rooms/${encodeURIComponent(code)}`);
}

// ---- Seat tokens: localStorage under the room code ----

export interface SeatToken {
  seat: number;
  token: string;
}

const tokenKey = (room: string) => `bgs:seat:${room.toUpperCase()}`;

export function loadToken(room: string): SeatToken | null {
  try {
    const t = JSON.parse(localStorage.getItem(tokenKey(room)) ?? 'null');
    return t && typeof t.token === 'string' ? t : null;
  } catch {
    return null;
  }
}

export function saveToken(room: string, t: SeatToken): void {
  localStorage.setItem(tokenKey(room), JSON.stringify(t));
}

export function dropToken(room: string): void {
  localStorage.removeItem(tokenKey(room));
}

// ---- WebSocket session ----

/** Errors after which reconnecting does not help. */
const FATAL = new Set(['room_not_found', 'room_full', 'game_started', 'replaced']);

/**
 * One seat's connection to a room. Joins with the stored token (or claims a
 * free seat with `name`), keeps the token, and reconnects with backoff after
 * a dropped connection.
 */
export class Session {
  private ws: WebSocket | null = null;
  private retry = 0;
  private closed = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  connected = false;

  constructor(
    public room: string,
    private name: string | null,
    private onMsg: (m: ServerMsg) => void,
    private onStatus: (connected: boolean) => void,
  ) {}

  open(): void {
    this.closed = false;
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/ws`);
    this.ws = ws;
    ws.onopen = () => {
      const t = loadToken(this.room);
      this.send({ type: 'join', room: this.room, token: t?.token ?? null, name: this.name });
    };
    ws.onmessage = (ev) => {
      let msg: ServerMsg;
      try {
        msg = JSON.parse(String(ev.data));
      } catch {
        return;
      }
      if (msg.type === 'joined') {
        saveToken(this.room, { seat: msg.seat, token: msg.token });
        this.retry = 0;
        this.setConnected(true);
      }
      if (msg.type === 'error' && FATAL.has(msg.code)) {
        if (msg.code === 'room_not_found') dropToken(this.room);
        this.closed = true;
      }
      this.onMsg(msg);
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.setConnected(false);
      if (!this.closed) {
        const delay = Math.min(10_000, 500 * 2 ** this.retry++);
        this.timer = setTimeout(() => this.open(), delay);
      }
    };
  }

  /** Reconnect now, e.g. after `replaced` when the user takes the seat back. */
  reopen(): void {
    this.close();
    this.retry = 0;
    this.open();
  }

  close(): void {
    this.closed = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.setConnected(false);
  }

  send(msg: ClientMsg): boolean {
    if (this.ws?.readyState !== WebSocket.OPEN) return false;
    this.ws.send(JSON.stringify(msg));
    return true;
  }

  private setConnected(c: boolean): void {
    if (this.connected === c) return;
    this.connected = c;
    this.onStatus(c);
  }
}
