// The engine's rules data, bundled at build time from crates/civ-draft/data.
// The building cards are replaced by the server's list (`GET /api/cards`),
// since the rules can change at runtime; the bundled ones are the fallback.
// Only ids and the English keys: names, icons and art come from card-forge.

import cardsJson from '../../crates/civ-draft/data/cards.json';
import resourcesJson from '../../crates/civ-draft/data/resources.json';
import wondersJson from '../../crates/civ-draft/data/wonders.json';
import type {
  Bundle,
  CardDef,
  Category,
  Cost,
  Effect,
  PublicPlayer,
  ResourceKey,
  ResourceRegistry,
  WonderDef,
} from './types';

export const CARDS = cardsJson as unknown as CardDef[];
export const WONDERS = wondersJson as unknown as WonderDef[];
export const REGISTRY = resourcesJson as unknown as ResourceRegistry;
/** Resource names in registry order (the currency included). */
export const RESOURCE_KEYS: ResourceKey[] = Object.keys(REGISTRY.resources);

let active = CARDS;

/** The card list that card ids refer to. */
export function activeCards(): CardDef[] {
  return active;
}

/** `id` equals the list index, as `card()` requires. */
function isCardList(list: unknown): list is CardDef[] {
  return (
    Array.isArray(list) &&
    list.length > 0 &&
    list.every((c: Partial<CardDef> | null, i) => c?.id === i && typeof c.key === 'string' && Array.isArray(c.effects))
  );
}

/** Make the server's cards active; the bundled ones when it cannot give them. */
export async function loadCards(fetcher: typeof fetch = fetch, timeoutMs = 5000): Promise<void> {
  try {
    const res = await fetcher('/api/cards', { signal: AbortSignal.timeout(timeoutMs) });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const { cards } = (await res.json()) as { cards?: unknown };
    if (!isCardList(cards)) throw new Error('unexpected card list');
    active = cards;
  } catch (err) {
    console.warn('GET /api/cards failed, using the bundled cards', err);
    active = CARDS;
  }
}

export function card(id: number): CardDef {
  const c = active[id];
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

export const RESOURCE_LABEL: Record<ResourceKey, string> = {
  coin: 'monety',
  wood: 'drewno',
  clay: 'glina',
  stone: 'kamień',
  ore: 'ruda',
  glass: 'szkło',
  loom: 'tkanina',
  papyrus: 'papirus',
};
export const RESOURCE_SHORT: Record<ResourceKey, string> = {
  coin: '💰',
  wood: 'Dr',
  clay: 'Gl',
  stone: 'Ka',
  ore: 'Ru',
  glass: 'Sz',
  loom: 'Tk',
  papyrus: 'Pa',
};
const SYMBOL_LABEL: Record<string, string> = {
  compass: 'cyrkiel',
  gear: 'koło zębate',
  tablet: 'tablica',
};

export function costText(cost: Cost): string {
  const parts: string[] = [];
  for (const r of RESOURCE_KEYS) {
    const n = cost[r];
    if (!n) continue;
    if (REGISTRY.resources[r].kind === 'currency') parts.push(`${n} 💰`);
    else parts.push(n > 1 ? `${RESOURCE_LABEL[r] ?? r}×${n}` : (RESOURCE_LABEL[r] ?? r));
  }
  return parts.length ? parts.join(', ') : 'za darmo';
}

/**
 * Alternatives of a `produce` effect, joined with "/". Single resources with
 * one shared amount read "kamień/drewno" or "drewno ×2" (`times` separates
 * the amount). Other bundles list every amount in registry order:
 * "2 drewno + 1 kamień", "2 drewno/1 glina + 1 ruda".
 */
export function optionsText(options: Bundle[], labels: Record<ResourceKey, string>, times = ' ×'): string {
  const label = (r: ResourceKey) => labels[r] ?? r;
  const amounts = new Set(options.flatMap((o) => Object.values(o)));
  if (amounts.size === 1 && options.every((o) => Object.keys(o).length === 1)) {
    const [amount] = amounts;
    const res = options.map((o) => label(Object.keys(o)[0])).join('/');
    return amount > 1 ? `${res}${times}${amount}` : res;
  }
  const keys = (o: Bundle) => [
    ...RESOURCE_KEYS.filter((r) => o[r]),
    ...Object.keys(o).filter((r) => !RESOURCE_KEYS.includes(r)),
  ];
  return options
    .map((o) =>
      keys(o)
        .map((r) => `${o[r]} ${label(r)}`)
        .join(' + '),
    )
    .join('/');
}

/** A short Polish description of an effect, for the text fallback. */
export function effectText(e: Effect): string {
  switch (e.type) {
    case 'produce':
      return optionsText(e.options as Bundle[], RESOURCE_LABEL);
    case 'points':
      return `${e.points} PZ`;
    case 'coins':
      return `${e.coins} 💰`;
    case 'shields':
      return `${e.shields} ⚔`;
    case 'science':
      return SYMBOL_LABEL[e.symbol as string] ?? 'nauka';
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
  const out: string[] = [RESOURCE_SHORT[w.resource] ?? w.resource];
  const add = (effects: Effect[]) => {
    for (const e of effects) {
      if (e.type === 'produce') out.push(optionsText(e.options as Bundle[], RESOURCE_SHORT, '×'));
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
