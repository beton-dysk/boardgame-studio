import { describe, expect, it } from 'vitest';
import type { WireDef, WireSlot, WireView } from './types';
import { buildTrack, doneNumbers, fuseModel, fuseSvg, trackFromView, trackLayout, trackSvg, trackToken, trackTotals } from './wire-track';

const def = (key: string, copies: number): WireDef => ({
  key,
  kind: key.split(':')[0],
  value: key.startsWith('number') ? Number(key.split(':')[1]) : null,
  copies,
  nameable: true,
  ends_game_on_cut: key.startsWith('hazard'),
});

function view(over: Partial<WireView> = {}): WireView {
  return { wires: [], stands: [], ...over } as unknown as WireView;
}

describe('the progress track', () => {
  it('puts the green token under a number after two cuts and on it when all are cut', () => {
    expect(trackToken(4, 0)).toBe('none');
    expect(trackToken(4, 1)).toBe('none');
    expect(trackToken(4, 2)).toBe('under');
    expect(trackToken(4, 3)).toBe('under');
    expect(trackToken(4, 4)).toBe('on');
    expect(trackToken(2, 2)).toBe('on');
    expect(trackToken(1, 1)).toBe('on');
    expect(trackToken(0, 0)).toBe('none');
  });

  it('places special wires between the numbers at their sort positions', () => {
    const v = view({
      track: {
        numbers: Array.from({ length: 12 }, (_, i) => ({ value: i + 1, total: 4, cut: 0 })),
        specials: [
          { wire: 'neutral:8.5', kind: 'neutral', pos: 8.5, total: 2, cut: 2, revealed: 0, ends_game_on_cut: false },
          { wire: 'hazard:3.5', kind: 'hazard', pos: 3.5, total: 1, cut: 0, revealed: 1, ends_game_on_cut: true },
        ],
      },
    });
    const items = buildTrack(v);
    expect(items).toHaveLength(14);
    expect(items.map((i) => i.label).slice(2, 6)).toEqual(['3', '3.5', '4', '5']);
    expect(items.findIndex((i) => i.key === 'neutral:8.5')).toBe(items.findIndex((i) => i.key === 'number:8') + 1);
    expect(items.find((i) => i.key === 'neutral:8.5')?.token).toBe('on');
    expect(items.find((i) => i.key === 'hazard:3.5')?.ends).toBe(true);
  });

  it('can be rebuilt from the stands when the server sends no track', () => {
    const cut = (wire: string): WireSlot => ({ state: 'cut', wire });
    const v = view({
      wires: [def('number:1', 2), def('number:2', 2), def('hazard:1.5', 1)],
      stands: [[cut('number:1'), cut('number:1'), cut('number:2')], [cut('hazard:1.5')]],
    });
    const t = trackFromView(v);
    expect(t.numbers).toHaveLength(12);
    expect(t.numbers[0]).toEqual({ value: 1, total: 2, cut: 2 });
    expect(t.numbers[1]).toEqual({ value: 2, total: 2, cut: 1 });
    expect(t.numbers[2].total).toBe(0);
    expect(t.specials[0]).toMatchObject({ pos: 1.5, cut: 1, total: 1 });
    const items = buildTrack(v);
    expect(doneNumbers(items)).toEqual([1]);
    expect(trackTotals(items)).toEqual({ cut: 4, total: 5 });
  });

  it('draws the tokens and gives them stable ids', () => {
    const v = view({
      track: {
        numbers: [
          { value: 1, total: 4, cut: 4 },
          { value: 2, total: 4, cut: 2 },
          { value: 3, total: 4, cut: 1 },
        ],
        specials: [],
      },
    });
    const svg = trackSvg(buildTrack(v));
    expect(svg).toContain('id="trk-number-1"');
    expect(svg).toContain('id="trk-tok-number-1"');
    expect(svg).toContain('class="trk-token on"');
    expect(svg).toContain('class="trk-token under"');
    expect(svg).not.toContain('id="trk-tok-number-3"');
    const { slots, width } = trackLayout(buildTrack(v));
    expect(slots).toHaveLength(3);
    expect(width).toBe(slots[2].x + slots[2].w);
  });
});

describe('the failure fuse', () => {
  it('burns one segment per failure and blows at the limit', () => {
    expect(fuseModel(0, 3)).toEqual({ failures: 0, limit: 3, burnt: 0, blown: false });
    expect(fuseModel(2, 3)).toMatchObject({ burnt: 2, blown: false });
    expect(fuseModel(5, 3)).toMatchObject({ burnt: 3, blown: true });
    const svg = fuseSvg(1, 4);
    expect((svg.match(/fz-seg burnt/g) ?? []).length).toBe(1);
    expect((svg.match(/fz-seg live/g) ?? []).length).toBe(3);
    expect(svg).toContain('fz-spark');
    expect(fuseSvg(4, 4)).toContain('blown');
    expect(fuseSvg(4, 4)).not.toContain('fz-spark');
  });
});
