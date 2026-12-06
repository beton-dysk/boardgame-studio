// The games the client has a UI for, their tab labels, and the helpers for the
// wire-coop missions (titles and mission cards come from the server, in Polish).

import type { GameId, GameInfo, MissionInfo } from './types';

export interface GameTab {
  id: GameId;
  /** Tab label. */
  label: string;
  /** Short brand in the page header. */
  brand: string;
  /** Title of the lobby page. */
  title: string;
}

export const TABS: GameTab[] = [
  { id: 'civ-draft', label: 'Cywilizacje', brand: '9TG', title: '9 Twarzy Grupy' },
  { id: 'wire-coop', label: 'Kable', brand: 'Kable', title: 'Gra kooperacyjna' },
];

export const DEFAULT_GAME: GameId = 'civ-draft';

export function isGameId(id: string | null | undefined): id is GameId {
  return TABS.some((t) => t.id === id);
}

export function tabOf(id: string | null | undefined): GameTab {
  return TABS.find((t) => t.id === id) ?? TABS[0];
}

/** The game of a room; servers before the multi-game protocol send none. */
export function roomGame(info: { game?: string; ruleset?: string } | null): GameId {
  const id = info?.game ?? info?.ruleset;
  return isGameId(id) ? id : DEFAULT_GAME;
}

// ---- Missions ----

type MissionRef = Pick<MissionInfo, 'id' | 'number' | 'title'>;

/** `Misja 3: Kable bez numeru`. Falls back to the id for a mission without a title. */
export function missionName(m: Partial<MissionRef> & Pick<MissionInfo, 'id'>): string {
  if (m.number == null || !m.title) return m.id;
  return `Misja ${m.number}: ${m.title}`;
}

/** Missions in the order of their numbers. */
export function sortMissions(list: MissionInfo[]): MissionInfo[] {
  return [...list].sort((a, b) => a.number - b.number);
}

export function playersText(r: { min: number; max: number }): string {
  return r.min === r.max ? `${r.min}` : `${r.min}–${r.max}`;
}

/** One block of a mission card: an optional heading and its lines. */
export interface CardBlock {
  heading: string | null;
  lines: string[];
}

const HEADING = /^[A-ZĄĆĘŁŃÓŚŹŻ][A-ZĄĆĘŁŃÓŚŹŻ \-–]*$/;

/**
 * Splits card text into blocks. Blocks are separated by an empty line; a first
 * line in capitals (`CEL`, `ŻETONY`) is the heading of its block. The front of
 * a card is one block of plain lines.
 */
export function cardBlocks(text: string): CardBlock[] {
  return text
    .split(/\n\s*\n/)
    .map((b) => b.split('\n').map((l) => l.trimEnd()).filter((l) => l.trim() !== ''))
    .filter((lines) => lines.length > 0)
    .map((lines) => {
      return HEADING.test(lines[0]) ? { heading: lines[0], lines: lines.slice(1) } : { heading: null, lines };
    });
}

// ---- GET /api/games ----

export function wireGame(games: GameInfo[] | null): GameInfo | null {
  return games?.find((g) => g.id === 'wire-coop') ?? null;
}
