import { describe, expect, it } from 'vitest';
import type { StandModel } from './wire';
import { arcOrder, arcPositions, arcSpan, arcSwing, MAX_ARC_SPAN, myStands, wireCellWidth } from './wire-arc';

const stand = (stand: number, seat: number): StandModel =>
  ({ stand, seat, name: `s${seat}`, mine: false, active: false, announced: false, index: 1, count: 1, title: '', slots: [], uncut: 0 }) as StandModel;

describe('the arc of the opponents', () => {
  it('works out how far the turned stands swing, from the outermost angle', () => {
    expect(arcSwing(arcPositions(0))).toBe(0);
    expect(arcSwing(arcPositions(1))).toBe(0);
    // Two stands turn by 10 degrees, three by 20, four or more by 30: sin(angle) / 2.
    expect(arcSwing(arcPositions(2))).toBeCloseTo(0.0868, 3);
    expect(arcSwing(arcPositions(3))).toBeCloseTo(0.171, 3);
    expect(arcSwing(arcPositions(4))).toBeCloseTo(0.25, 3);
    expect(arcSwing(arcPositions(7))).toBeCloseTo(0.25, 3);
  });


  it('spans at most 60 degrees whatever the number of stands', () => {
    for (let n = 0; n <= 8; n++) {
      const pos = arcPositions(n);
      expect(pos).toHaveLength(n);
      if (n > 1) expect(pos[n - 1].angle - pos[0].angle).toBeLessThanOrEqual(MAX_ARC_SPAN);
      expect(arcSpan(n)).toBeLessThanOrEqual(MAX_ARC_SPAN);
    }
  });

  it('puts a single stand straight ahead and spreads several symmetrically', () => {
    expect(arcPositions(1)).toEqual([{ index: 0, angle: 0, rotate: 0, drop: 0 }]);
    expect(arcPositions(2).map((p) => p.angle)).toEqual([-10, 10]);
    expect(arcPositions(4).map((p) => p.angle)).toEqual([-30, -10, 10, 30]);
    expect(arcPositions(3).map((p) => p.angle)).toEqual([-20, 0, 20]);
  });

  it('turns every stand towards me and lets the outer ones drop', () => {
    const pos = arcPositions(4);
    // The left stand leans counter-clockwise (negative), the right one clockwise.
    expect(pos[0].rotate).toBeLessThan(0);
    expect(pos[3].rotate).toBeGreaterThan(0);
    expect(pos[0].drop).toBe(1);
    expect(pos[3].drop).toBe(1);
    expect(pos[1].drop).toBeGreaterThan(0);
    expect(pos[1].drop).toBeLessThan(1);
    expect(arcPositions(3)[1].drop).toBe(0);
  });

  it('orders the others clockwise from my seat and keeps the two stands of a seat together', () => {
    // Two players: I am seat 1 and hold stands 1 and 3, seat 0 holds 0 and 2.
    const two = [stand(0, 0), stand(1, 1), stand(2, 0), stand(3, 1)];
    expect(arcOrder(two, 1, 2).map((s) => s.stand)).toEqual([0, 2]);
    expect(myStands(two, 1).map((s) => s.stand)).toEqual([1, 3]);
    // Four players, I am seat 2: seats 3, 0, 1 from left to right.
    const four = [stand(0, 0), stand(1, 1), stand(2, 2), stand(3, 3)];
    expect(arcOrder(four, 2, 4).map((s) => s.seat)).toEqual([3, 0, 1]);
  });

  it('shrinks the wires on a narrow screen but never below a tappable minimum', () => {
    expect(wireCellWidth(1400, 24, 2)).toBe(30);
    expect(wireCellWidth(390, 36, 3)).toBeLessThan(wireCellWidth(1400, 36, 3));
    expect(wireCellWidth(100, 100, 4)).toBe(8);
  });
});
