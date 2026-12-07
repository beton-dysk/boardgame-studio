import { describe, expect, it } from 'vitest';
import {
  CARDS,
  activeCards,
  card,
  loadCards,
  costText,
  effectText,
  optionsText,
  production,
  REGISTRY,
  RESOURCE_KEYS,
  RESOURCE_LABEL,
  RESOURCE_SHORT,
  WONDERS,
} from './data';
import type { Bundle, Effect, PublicPlayer } from './types';

const byKey = (key: string, age: number) => CARDS.find((c) => c.key === key && c.age === age)!;

describe('rules data format', () => {
  it('names every resource of the registry, in order', () => {
    expect(RESOURCE_KEYS).toEqual(['coin', 'wood', 'clay', 'stone', 'ore', 'glass', 'loom', 'papyrus']);
    for (const r of RESOURCE_KEYS) {
      expect(RESOURCE_LABEL[r]).toBeTruthy();
      expect(RESOURCE_SHORT[r]).toBeTruthy();
    }
  });

  it('uses only registry names in costs, produce options and wonders', () => {
    const effects: Effect[] = [
      ...CARDS.flatMap((c) => c.effects),
      ...WONDERS.flatMap((w) => w.sides.flatMap((s) => s.stages.flatMap((st) => st.effects))),
    ];
    const costs = [...CARDS.map((c) => c.cost), ...WONDERS.flatMap((w) => w.sides.flatMap((s) => s.stages.map((st) => st.cost)))];
    for (const cost of costs) for (const r of Object.keys(cost)) expect(RESOURCE_KEYS).toContain(r);
    for (const e of effects) {
      if (e.type === 'produce') {
        for (const o of e.options as Bundle[]) for (const r of Object.keys(o)) expect(RESOURCE_KEYS).toContain(r);
        expect(e).not.toHaveProperty('amount');
        if ('tradeable' in e) expect(e.tradeable).toBe(false);
      }
      if (e.type === 'science') expect(REGISTRY.symbols).toContain(e.symbol);
    }
    for (const w of WONDERS) expect(REGISTRY.resources[w.resource].kind).not.toBe('currency');
    for (const c of CARDS) expect(c).not.toHaveProperty('chain_from');
  });
});

describe('text fallback', () => {
  it('writes sparse costs in registry order', () => {
    expect(costText({})).toBe('za darmo');
    expect(costText(byKey('Timber Yard', 1).cost)).toBe('1 💰');
    expect(costText(byKey('Statue', 2).cost)).toBe('drewno, ruda×2');
    expect(costText({ papyrus: 1, coin: 2, wood: 1 })).toBe('2 💰, drewno, papirus');
  });

  it('describes produce options', () => {
    expect(effectText(byKey('Timber Yard', 1).effects[0])).toBe('kamień/drewno');
    expect(effectText(byKey('Sawmill', 2).effects[0])).toBe('drewno ×2');
    expect(effectText(byKey('Forum', 2).effects[0])).toBe('szkło/tkanina/papirus');
    expect(optionsText([{ wood: 1, clay: 1 }, { stone: 2 }], RESOURCE_SHORT)).toBe('1 Dr + 1 Gl/2 Ka');
  });

  it('describes bundles of several resources', () => {
    // Registry order, not the order of the bundle's keys.
    expect(effectText({ type: 'produce', options: [{ stone: 1, wood: 2 }] })).toBe('2 drewno + 1 kamień');
    expect(effectText({ type: 'produce', options: [{ wood: 2 }, { ore: 1, clay: 1 }] })).toBe(
      '2 drewno/1 glina + 1 ruda',
    );
    expect(optionsText([{ wood: 2 }, { clay: 1 }], RESOURCE_LABEL)).toBe('2 drewno/1 glina');
  });

  it('describes science symbols by name', () => {
    expect(effectText(byKey('Workshop', 1).effects[0])).toBe('koło zębate');
  });

  it('lists a player production with the wonder resource first', () => {
    const p: PublicPlayer = {
      wonder: WONDERS.findIndex((w) => w.resource === 'ore'),
      side: 0,
      stages_built: 0,
      coins: 3,
      built: [byKey('Timber Yard', 1).id, byKey('Sawmill', 2).id],
      hand_size: 7,
      military_victories: 0,
      defeats: 0,
      free_build_used_age: 0,
    };
    expect(production(p)).toEqual(['Ru', 'Ka/Dr', 'Dr×2']);
  });
});

describe('loadCards', () => {
  const reply = (body: unknown, status = 200) => async () => new Response(JSON.stringify(body), { status });

  it('takes the card definitions from the server', async () => {
    const changed = CARDS.map((c) => (c.id === 0 ? { ...c, cost: { coin: 9 } } : c));
    await loadCards(reply({ cards: changed }));
    expect(card(0).cost).toEqual({ coin: 9 });
  });

  it('falls back to the bundled cards', async () => {
    const offline = async () => Promise.reject(new Error('offline'));
    for (const fetcher of [offline, reply({}, 500), reply({ cards: [] }), reply({ cards: [{ id: 5 }] })]) {
      await loadCards(reply({ cards: CARDS.slice(0, 1) }));
      await loadCards(fetcher);
      expect(activeCards()).toBe(CARDS);
    }
  });
});
