// Pure logic of the /devices panel (docs/devices-api.md): pin validation, building the PUT body
// and the LCD preview. No DOM, no I/O.

export type PinMode = 'off' | 'output' | 'pwm' | 'input' | 'input_pullup';
export interface Pin { pin: number; mode: PinMode; value?: number }
export interface Lcd { lines: string[]; backlight: boolean; brightness: number }
export interface DeviceState {
  rev: number;
  lcd: Lcd;
  pins: Pin[];
  action: { seq: number; kind: string };
}
export interface DeviceReport {
  fw?: string; ip?: string; rssi?: number; uptime_s?: number; applied_rev?: number;
  lcd_addr?: string; i2c?: string[]; inputs?: { pin: number; value: number }[]; msg?: string;
}
export interface DeviceInfo {
  id: string;
  online: boolean;
  last_seen_ms_ago: number | null;
  report: DeviceReport | null;
  report_ms_ago: number | null;
  state: DeviceState;
}

export const LCD_COLS = 16;
/** Pins usable as output, pwm and input. */
export const IO_PINS = [2, 4, 5, 12, 13, 14, 15, 16, 17, 18, 19, 23, 25, 26, 27, 32, 33];
/** Input-only pins. */
export const INPUT_ONLY_PINS = [34, 35, 36, 39];
export const ALL_PINS = [...IO_PINS, ...INPUT_ONLY_PINS].sort((a, b) => a - b);

const PIN_LABELS: Record<number, string> = {
  2: 'GPIO2 (wbudowana niebieska dioda)',
  36: 'VP (GPIO36)',
  39: 'VN (GPIO39)',
};

export function pinLabel(pin: number): string {
  return PIN_LABELS[pin] ?? `GPIO${pin}`;
}

export function pinModes(pin: number): PinMode[] {
  return INPUT_ONLY_PINS.includes(pin)
    ? ['off', 'input', 'input_pullup']
    : ['off', 'output', 'pwm', 'input', 'input_pullup'];
}

export const MODE_LABELS: Record<PinMode, string> = {
  off: 'wyłączony',
  output: 'wyjście',
  pwm: 'PWM',
  input: 'wejście',
  input_pullup: 'wejście (pull-up)',
};

export function isInputMode(m: PinMode): boolean {
  return m === 'input' || m === 'input_pullup';
}

export function clampInt(v: number, min: number, max: number): number {
  if (!Number.isFinite(v)) return min;
  return Math.min(max, Math.max(min, Math.round(v)));
}

/** A problem with the pin list, in Polish, or null when it is valid. */
export function pinProblem(pins: Pin[]): string | null {
  const seen = new Set<number>();
  for (const p of pins) {
    if (!ALL_PINS.includes(p.pin)) return `Pin ${p.pin} jest niedozwolony`;
    if (seen.has(p.pin)) return `Pin ${p.pin} występuje więcej niż raz`;
    seen.add(p.pin);
    if (!pinModes(p.pin).includes(p.mode)) return `Pin ${p.pin} nie obsługuje trybu ${MODE_LABELS[p.mode]}`;
  }
  return null;
}

/** A pin entry with the mode's default value (output 0, pwm 0, inputs none). */
export function makePin(pin: number, mode: PinMode, prev?: Pin): Pin {
  if (mode === 'output') return { pin, mode, value: prev?.mode === 'output' ? prev.value ?? 0 : 0 };
  if (mode === 'pwm') return { pin, mode, value: prev?.mode === 'pwm' ? clampInt(prev.value ?? 0, 0, 255) : 0 };
  return { pin, mode };
}

export function freePins(pins: Pin[]): number[] {
  const used = new Set(pins.map((p) => p.pin));
  return ALL_PINS.filter((p) => !used.has(p));
}

export function setPin(pins: Pin[], next: Pin): Pin[] {
  const out = pins.map((p) => (p.pin === next.pin ? next : p));
  return out.some((p) => p.pin === next.pin) ? out : [...out, next].sort((a, b) => a.pin - b.pin);
}

export function removePin(pins: Pin[], pin: number): Pin[] {
  return pins.filter((p) => p.pin !== pin);
}

export function clampLine(s: string): string {
  return Array.from(s).slice(0, LCD_COLS).join('');
}

const PL_MAP: Record<string, string> = {
  ą: 'a', ć: 'c', ę: 'e', ł: 'l', ń: 'n', ó: 'o', ś: 's', ź: 'z', ż: 'z',
  Ą: 'A', Ć: 'C', Ę: 'E', Ł: 'L', Ń: 'N', Ó: 'O', Ś: 'S', Ź: 'Z', Ż: 'Z',
};

/** What the HD44780 shows: Polish letters mapped to ASCII, other non-ASCII to '?', padded to 16. */
export function lcdPreview(line: string): string {
  const mapped = Array.from(clampLine(line))
    .map((c) => PL_MAP[c] ?? (c.charCodeAt(0) >= 32 && c.charCodeAt(0) < 127 ? c : '?'))
    .join('');
  return mapped.padEnd(LCD_COLS, ' ');
}

export function lcdLit(lcd: Lcd): boolean {
  return lcd.backlight && lcd.brightness > 0;
}

/** Pin lists are equal (order-insensitive). */
export function pinsEqual(a: Pin[], b: Pin[]): boolean {
  if (a.length !== b.length) return false;
  const key = (p: Pin) => `${p.pin}:${p.mode}:${p.value ?? ''}`;
  const sb = new Set(b.map(key));
  return a.every((p) => sb.has(key(p)));
}

export interface PutBody { lcd?: Partial<Lcd>; pins?: Pin[] }

/** The PUT /state body with only what differs between `draft` and the server state `base`; null when nothing does. */
export function buildPutBody(base: Pick<DeviceState, 'lcd' | 'pins'>, draft: Pick<DeviceState, 'lcd' | 'pins'>): PutBody | null {
  const body: PutBody = {};
  const lcd: Partial<Lcd> = {};
  const lines = draft.lcd.lines.map(clampLine);
  if (lines.length !== base.lcd.lines.length || lines.some((l, i) => l !== base.lcd.lines[i])) lcd.lines = lines;
  if (draft.lcd.backlight !== base.lcd.backlight) lcd.backlight = draft.lcd.backlight;
  if (draft.lcd.brightness !== base.lcd.brightness) lcd.brightness = clampInt(draft.lcd.brightness, 0, 255);
  if (Object.keys(lcd).length) body.lcd = lcd;
  if (!pinsEqual(draft.pins, base.pins)) body.pins = draft.pins;
  return Object.keys(body).length ? body : null;
}

export function inputValue(report: DeviceReport | null, pin: number): number | null {
  return report?.inputs?.find((i) => i.pin === pin)?.value ?? null;
}

export function fmtUptime(s: number | undefined): string {
  if (s === undefined) return '–';
  const d = Math.floor(s / 86400), hh = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
  if (d) return `${d} d ${hh} h`;
  if (hh) return `${hh} h ${m} min`;
  if (m) return `${m} min ${sec} s`;
  return `${sec} s`;
}

export function fmtAgo(ms: number | null): string {
  if (ms === null) return 'nigdy';
  const s = Math.round(ms / 1000);
  if (s < 2) return 'przed chwilą';
  if (s < 60) return `${s} s temu`;
  if (s < 3600) return `${Math.floor(s / 60)} min temu`;
  return `${Math.floor(s / 3600)} h temu`;
}

/** Whether the device applied the desired state: "zastosowano" or "czeka". */
export function applyStatus(d: DeviceInfo): 'zastosowano' | 'czeka' {
  return d.report?.applied_rev === d.state.rev ? 'zastosowano' : 'czeka';
}
