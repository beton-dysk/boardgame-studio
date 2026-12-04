// The engine's rules data, bundled at build time from crates/civ-draft/data.
// Only ids and the English keys: names, icons and art come from card-forge.

import cardsJson from '../../crates/civ-draft/data/cards.json';
import wondersJson from '../../crates/civ-draft/data/wonders.json';
import type { CardDef, Category, Cost, Effect, PublicPlayer, WonderDef } from './types';

export const CARDS = cardsJson as unknown as CardDef[];
export const WONDERS = wondersJson as unknown as WonderDef[];

export function card(id: number): CardDef {
  const c = CARDS[id];
  if (!c || c.id !== id) throw new Error(`unknown card ${id}`);
  return c;
}

export function wonder(id: number): WonderDef {
  const w = WONDERS[id];
  if (!w || w.id !== id) throw new Error(`unknown wonder ${id}`);
  return w;
}

export const CATEGORIES: Category[] = [
  'raw',
  'manufactured',
  'civilian',
  'commercial',
  'military',
  'scientific',
  'guild',
];

export const CATEGORY_LABEL: Record<Category, string> = {
  raw: 'Surowce',
  manufactured: 'Wyroby',
  civilian: 'Cywilne',
  commercial: 'Handlowe',
  military: 'Militarne',
  scientific: 'Naukowe',
  guild: 'Gildie',
};

export const RESOURCE_LABEL = ['drewno', 'glina', 'kamień', 'ruda', 'szkło', 'tkanina', 'papirus'];
export const RESOURCE_SHORT = ['Dr', 'Gl', 'Ka', 'Ru', 'Sz', 'Tk', 'Pa'];
const SYMBOL_LABEL = ['cyrkiel', 'koło zębate', 'tablica'];

export function costText(cost: Cost): string {
  const parts: string[] = [];
  if (cost.coins) parts.push(`${cost.coins} 💰`);
  cost.resources.forEach((n, r) => {
    if (n) parts.push(n > 1 ? `${RESOURCE_LABEL[r]}×${n}` : RESOURCE_LABEL[r]);
  });
  return parts.length ? parts.join(', ') : 'za darmo';
}

/** A short Polish description of an effect, for the text fallback. */
export function effectText(e: Effect): string {
  switch (e.type) {
    case 'produce': {
      const res = (e.resources as number[]).map((r) => RESOURCE_LABEL[r]).join('/');
      const amount = e.amount as number;
      return amount > 1 ? `${res} ×${amount}` : res;
    }
    case 'points':
      return `${e.points} PZ`;
    case 'coins':
      return `${e.coins} 💰`;
    case 'shields':
      return `${e.shields} ⚔`;
    case 'science':
      return SYMBOL_LABEL[e.symbol as number] ?? 'nauka';
    case 'science_choice':
      return 'dowolny symbol nauki';
    case 'trade_discount':
      return 'tańszy handel';
    case 'coins_per':
      return `${e.coins} 💰 za…`;
    case 'points_per':
      return `${e.points} PZ za…`;
    case 'free_build_once_per_age':
      return 'darmowa budowa raz na epokę';
    case 'build_from_discard':
      return 'budowa z odrzuconych';
    case 'play_seventh_card':
      return '7. karta';
    case 'copy_neighbour_guild':
      return 'kopia gildii sąsiada';
    default:
      return e.type;
  }
}

/** Shields of a player: built cards plus built wonder stages. */
export function shields(p: PublicPlayer): number {
  let total = 0;
  const add = (effects: Effect[]) => {
    for (const e of effects) if (e.type === 'shields') total += e.shields as number;
  };
  for (const id of p.built) add(card(id).effects);
  for (const stage of wonder(p.wonder).sides[p.side].stages.slice(0, p.stages_built)) add(stage.effects);
  return total;
}

/**
 * Production of a player as display strings: the wonder's base resource, then
 * every `produce` effect of built cards and wonder stages. Choices read "a/b".
 */
export function production(p: PublicPlayer): string[] {
  const w = wonder(p.wonder);
  const out: string[] = [RESOURCE_SHORT[w.resource]];
  const add = (effects: Effect[]) => {
    for (const e of effects) {
      if (e.type !== 'produce') continue;
      const res = (e.resources as number[]).map((r) => RESOURCE_SHORT[r]).join('/');
      const amount = e.amount as number;
      out.push(amount > 1 ? `${res}×${amount}` : res);
    }
  };
  for (const id of p.built) add(card(id).effects);
  for (const stage of w.sides[p.side].stages.slice(0, p.stages_built)) add(stage.effects);
  return out;
}

export function builtByCategory(p: PublicPlayer): Map<Category, number[]> {
  const groups = new Map<Category, number[]>();
  for (const cat of CATEGORIES) groups.set(cat, []);
  for (const id of p.built) groups.get(card(id).category)!.push(id);
  return groups;
}
