import { describe, expect, it } from 'vitest';
import {
  applyStatus, buildPutBody, clampLine, fmtAgo, fmtUptime, freePins, inputValue, lcdPreview, makePin,
  pinLabel, pinModes, pinProblem, removePin, setPin, type DeviceInfo, type DeviceState,
} from './logic';

const base: Pick<DeviceState, 'lcd' | 'pins'> = {
  lcd: { lines: ['Hello', 'World'], backlight: true, brightness: 255 },
  pins: [{ pin: 2, mode: 'output', value: 1 }],
};
const copy = () => structuredClone(base);

describe('pins', () => {
  it('validates', () => {
    expect(pinProblem(base.pins)).toBeNull();
    expect(pinProblem([{ pin: 21, mode: 'output', value: 0 }])).toMatch(/niedozwolony/);
    expect(pinProblem([{ pin: 34, mode: 'output', value: 0 }])).toMatch(/nie obsługuje/);
    expect(pinProblem([{ pin: 4, mode: 'off' }, { pin: 4, mode: 'input' }])).toMatch(/więcej niż raz/);
  });
  it('labels and modes', () => {
    expect(pinLabel(36)).toContain('VP');
    expect(pinLabel(39)).toContain('VN');
    expect(pinLabel(2)).toContain('niebieska');
    expect(pinLabel(4)).toBe('GPIO4');
    expect(pinModes(35)).not.toContain('output');
    expect(pinModes(4)).toContain('pwm');
  });
  it('makes, sets, removes', () => {
    expect(makePin(4, 'output')).toEqual({ pin: 4, mode: 'output', value: 0 });
    expect(makePin(4, 'pwm', { pin: 4, mode: 'pwm', value: 300 })).toEqual({ pin: 4, mode: 'pwm', value: 255 });
    expect(makePin(4, 'input', { pin: 4, mode: 'output', value: 1 })).toEqual({ pin: 4, mode: 'input' });
    const p = setPin(base.pins, { pin: 4, mode: 'input' });
    expect(p.map((x) => x.pin)).toEqual([2, 4]);
    expect(setPin(p, { pin: 4, mode: 'off' })[1].mode).toBe('off');
    expect(removePin(p, 2)).toEqual([{ pin: 4, mode: 'input' }]);
    expect(freePins(p)).not.toContain(4);
  });
});

describe('buildPutBody', () => {
  it('is null without changes', () => expect(buildPutBody(base, copy())).toBeNull());
  it('sends only changed lcd fields', () => {
    const d = copy();
    d.lcd.lines[1] = 'x'.repeat(20);
    d.lcd.brightness = 100;
    expect(buildPutBody(base, d)).toEqual({ lcd: { lines: ['Hello', 'x'.repeat(16)], brightness: 100 } });
  });
  it('sends the full pin list when pins change', () => {
    const d = copy();
    d.pins.push({ pin: 34, mode: 'input' });
    expect(buildPutBody(base, d)).toEqual({ pins: d.pins });
  });
});

describe('lcd preview', () => {
  it('maps Polish letters and pads', () => {
    expect(lcdPreview('Zażółć gęślą')).toBe('Zazolc gesla    ');
    expect(lcdPreview('')).toHaveLength(16);
    expect(lcdPreview('€')).toBe('?               ');
  });
  it('clamps by characters', () => {
    expect(clampLine('ą'.repeat(20))).toHaveLength(16);
  });
});

describe('formatting and status', () => {
  const dev = (applied: number | undefined): DeviceInfo => ({
    id: 'esp1', online: true, last_seen_ms_ago: 10, report_ms_ago: 10,
    report: applied === undefined ? null : { applied_rev: applied, inputs: [{ pin: 34, value: 1 }] },
    state: { ...base, rev: 7, action: { seq: 0, kind: 'none' } },
  });
  it('applyStatus', () => {
    expect(applyStatus(dev(7))).toBe('zastosowano');
    expect(applyStatus(dev(6))).toBe('czeka');
    expect(applyStatus(dev(undefined))).toBe('czeka');
  });
  it('inputValue', () => {
    expect(inputValue(dev(7).report, 34)).toBe(1);
    expect(inputValue(dev(7).report, 35)).toBeNull();
    expect(inputValue(null, 34)).toBeNull();
  });
  it('time', () => {
    expect(fmtUptime(125)).toBe('2 min 5 s');
    expect(fmtUptime(undefined)).toBe('–');
    expect(fmtAgo(null)).toBe('nigdy');
    expect(fmtAgo(5000)).toBe('5 s temu');
  });
});
