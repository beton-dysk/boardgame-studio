import { describe, expect, it } from 'vitest';
import type { MissionInfo, WireEquipment, WireHelper } from './types';
import {
  equipmentCardModel,
  equipmentCardSvg,
  fitParagraphs,
  greenTokenSvg,
  helperCardModel,
  helperCardSvg,
  infoTokenSvg,
  missionCardModel,
  missionCardSvg,
  shorten,
  unlockText,
  wrapText,
} from './wire-cards';

const mission: MissionInfo = {
  id: 'example-basic',
  number: 1,
  title: 'Pierwsze cięcie',
  description: '',
  players: { min: 2, max: 5 },
  card: {
    front: 'Gracze: 2–5.\nKable: wartości 1–12, po 4 sztuki (48 kabli).\nLimit błędów: tyle, ilu jest graczy.',
    back: 'CEL\nPrzeciąć wszystkie kable, zanim licznik błędów dojdzie do limitu. Wygrywacie razem.\n\nTURA\nW swojej turze wykonujesz jedną akcję.\n• Strzał. Wskaż kabel.',
  },
};

const helper: WireHelper = {
  seat: 0,
  id: 'h',
  name: 'Saper',
  description: 'opis',
  effect: { type: 'double_detector' },
  uses: 1,
  uses_left: 1,
  used: false,
  side: 'front',
};

const eq = (over: Partial<WireEquipment> = {}): WireEquipment => ({
  id: 'probe',
  number: 1,
  description: 'x',
  uses: 2,
  uses_left: 2,
  effect: { type: 'reveal_parity', modulus: 2 },
  unlock: { cut: { value: 1, count: 2 } },
  unlocked: false,
  progress: { have: 1, need: 2 },
  ...over,
});

describe('text fitting', () => {
  it('wraps words and cuts overlong ones', () => {
    expect(wrapText('ala ma kota i psa', 9)).toEqual(['ala ma', 'kota i', 'psa']);
    expect(wrapText('abcdefghij', 4)).toEqual(['abcd', 'efgh', 'ij']);
    expect(wrapText('', 5)).toEqual([]);
  });

  it('shortens to the first sentence', () => {
    expect(shorten('Pierwsze zdanie. Drugie zdanie.', 80)).toBe('Pierwsze zdanie.');
    expect(shorten('x'.repeat(50), 10)).toBe(`${'x'.repeat(9)}…`);
  });

  it('shrinks the font until the text fits, then cuts with an ellipsis', () => {
    const small = fitParagraphs([{ text: 'krótki tekst' }], 190, 200);
    expect(small.size).toBe(13);
    expect(small.cut).toBe(false);
    const long = fitParagraphs([{ text: 'słowo '.repeat(400) }], 190, 100);
    expect(long.size).toBe(9);
    expect(long.cut).toBe(true);
    expect(long.lines[long.lines.length - 1].text.endsWith('…')).toBe(true);
    expect(long.lines.length * long.lineH).toBeLessThanOrEqual(100);
  });
});

describe('tokens', () => {
  it('draws the green token under or on a number and an info token with its value', () => {
    expect(greenTokenSvg(true)).toContain('green on');
    expect(greenTokenSvg(false)).toContain('green under');
    expect(infoTokenSvg({ value: 7, exact: true })).toContain('>7</text>');
    expect(infoTokenSvg({ value: 7, exact: true })).not.toContain('fuzzy');
    expect(infoTokenSvg({ value: 7, exact: false })).toContain('fuzzy');
    expect(infoTokenSvg({ value: 7, exact: false })).toContain('±');
  });
});

describe('mission card', () => {
  it('is built from the mission data: setup on the front, short rules on the back', () => {
    const m = missionCardModel(mission);
    expect(m.number).toBe(1);
    expect(m.front).toHaveLength(3);
    expect(m.back.map((b) => b.heading)).toEqual(['CEL', 'TURA']);
    expect(m.back[0].text).toBe('Przeciąć wszystkie kable, zanim licznik błędów dojdzie do limitu.');
  });

  it('draws the two sides with the title and the number badge', () => {
    const m = missionCardModel(mission);
    const front = missionCardSvg(m, 'front');
    const back = missionCardSvg(m, 'back');
    expect(front).toContain('mission front');
    expect(front).toContain('PRZYGOTOWANIE');
    expect(front).toContain('Pierwsze');
    expect(front).toContain('Limit błędów');
    expect(back).toContain('mission back');
    expect(back).toContain('ZASADY');
    expect(back).toContain('Przeciąć');
    expect(front).not.toBe(back);
    expect(front).toContain('rx="18"');
  });

  it('escapes text', () => {
    const svg = missionCardSvg({ ...missionCardModel(mission), title: 'A <b> & "c"' }, 'front');
    expect(svg).not.toContain('<b>');
    expect(svg).toContain('&lt;b&gt;');
  });
});

describe('helper card', () => {
  it('shows the front while unused and the back once used', () => {
    const m = helperCardModel(helper);
    expect(m.side).toBe('front');
    expect(helperCardSvg(m)).toContain('GOTOWY');
    expect(helperCardSvg(m)).toContain('unused front');
    const used = helperCardModel({ ...helper, used: true, uses_left: 0, side: 'back' });
    expect(used.side).toBe('back');
    expect(helperCardSvg(used)).toContain('UŻYTY');
    expect(helperCardSvg(used)).toContain('used back');
    // Both sides can be drawn, for the flip.
    expect(helperCardSvg(m, 'back')).toContain('UŻYTY');
  });

  it('derives the side from `used` for a server without `side`', () => {
    expect(helperCardModel({ ...helper, side: undefined, used: true }).side).toBe('back');
  });
});

describe('equipment card', () => {
  it('says what unlocks a card and how far it is', () => {
    expect(unlockText(eq())).toBe('Potnij 2× numer 1');
    expect(unlockText(eq({ unlock: null }))).toBeNull();
    const m = equipmentCardModel(eq(), 'Test parzystości', 'Sprawdź parzystość.');
    expect(m.locked).toBe(true);
    const svg = equipmentCardSvg(m);
    expect(svg).toContain('equipment locked');
    expect(svg).toContain('Potnij 2× numer 1');
    expect(svg).toContain('>1/2<');
  });

  it('draws an unlocked card with its uses and a ready stamp', () => {
    const m = equipmentCardModel(eq({ unlocked: true, unlock: null, progress: null, uses_left: 1 }), 'Zerknięcie', 'Zobacz kabel.');
    expect(m.locked).toBe(false);
    const svg = equipmentCardSvg(m);
    expect(svg).toContain('equipment unlocked');
    expect(svg).toContain('GOTOWA');
    expect(svg).not.toContain('Potnij');
    expect(svg).toContain('Zerknięcie');
  });

  it('treats a card from a server without lock fields as unlocked', () => {
    const m = equipmentCardModel({ ...eq(), unlocked: undefined, unlock: undefined, progress: undefined, number: undefined }, 'X', 'y');
    expect(m.locked).toBe(false);
    expect(m.number).toBeNull();
  });
});
