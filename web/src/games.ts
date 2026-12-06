// The games the client has a UI for, their tab labels, and the Polish texts
// for the built-in wire-coop missions (the server sends English data texts).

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

const MISSION_TEXT: Record<string, { name: string; description: string }> = {
  'example-basic': { name: 'Podstawowa', description: 'Tylko kable z numerami.' },
  'example-hazard': { name: 'Niebezpieczne kable', description: 'W rzędach kryją się dwa niebezpieczne kable: ujawnienie któregokolwiek od razu kończy grę przegraną.' },
  'example-neutral': { name: 'Kable neutralne', description: 'Dwa kable neutralne nie mają numeru, ale też trzeba je przeciąć.' },
  'example-short': { name: 'Krótki zestaw', description: 'Po dwa kable z każdego numeru i niższy limit porażek.' },
  'example-silent': { name: 'Po cichu', description: 'Bez samodzielnego cięcia; wartość nazwana w nieudanym wskazaniu pozostaje tajna.' },
  'example-ordered': { name: 'Po kolei', description: 'Numery trzeba przecinać w trzech grupach po kolei; każdy zaczyna z jednym odkrytym kablem.' },
  'example-blind-tokens': { name: 'Ślepe znaczniki', description: 'Nieudane wskazanie nie zostawia znacznika, jeden kabel jest niebezpieczny, a każdy gracz może raz ujawnić jeden swój kabel.' },
  'example-countdown': { name: 'Odliczanie', description: 'Krótki zestaw kabli do przecięcia w ciągu 24 akcji.' },
};

export function missionName(m: Pick<MissionInfo, 'id'>): string {
  return MISSION_TEXT[m.id]?.name ?? m.id;
}

/** Polish text for a built-in mission, else the server's (data) description. */
export function missionDescription(m: MissionInfo): string {
  return MISSION_TEXT[m.id]?.description ?? m.description;
}

export function playersText(r: { min: number; max: number }): string {
  return r.min === r.max ? `${r.min}` : `${r.min}–${r.max}`;
}

// ---- GET /api/games ----

export function wireGame(games: GameInfo[] | null): GameInfo | null {
  return games?.find((g) => g.id === 'wire-coop') ?? null;
}
