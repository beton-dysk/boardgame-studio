// Pure helpers and hand-written SVG for the lab dashboard (no chart library).

import type { Histogram, MeanStat, RateStat } from './lab-api';

const NS = 'http://www.w3.org/2000/svg';

export function clamp01(x: number): number {
  return Math.min(1, Math.max(0, x));
}

/** Geometry of one rate bar: dot, CI whisker and baseline, as fractions 0..1. */
export interface RateBar { rate: number; lo: number; hi: number; baseline: number | null }

export function rateBar(r: RateStat): RateBar {
  const lo = clamp01(Math.min(r.ci_low, r.rate));
  const hi = clamp01(Math.max(r.ci_high, r.rate));
  return { rate: clamp01(r.rate), lo, hi, baseline: r.baseline === null ? null : clamp01(r.baseline) };
}

/** Upper end of a shared 0..max axis: a round value above every CI and baseline. */
export function rateAxisMax(rates: RateStat[]): number {
  const top = Math.max(0.1, ...rates.map((r) => Math.max(r.ci_high, r.baseline ?? 0)));
  const steps = [0.1, 0.2, 0.25, 0.5, 0.75, 1];
  return steps.find((s) => s >= top) ?? 1;
}

export function pct(x: number, digits = 1): string {
  return `${(x * 100).toFixed(digits).replace('.', ',')}%`;
}

export function num(x: number, digits = 1): string {
  return x.toFixed(digits).replace('.', ',');
}

/** Histogram bins with their inclusive label range. */
export function histBins(hist: Histogram): { from: number; to: number; count: number }[] {
  return hist.counts.map((count, i) => {
    const from = hist.min + i * hist.bin_width;
    return { from, to: from + hist.bin_width - 1, count };
  });
}

export interface Segment { id: string; value: number; start: number }

/** Stacks positive values left to right; zero, negative or non-finite ones are dropped. */
export function stackSegments(values: Record<string, number>): { segments: Segment[]; total: number } {
  let total = 0;
  const segments: Segment[] = [];
  for (const [id, value] of Object.entries(values)) {
    if (!Number.isFinite(value) || value <= 0) continue;
    segments.push({ id, value, start: total });
    total += value;
  }
  return { segments, total };
}

/** Share of games per loss cause, biggest first. */
export function lossShares(causes: Record<string, number>): { cause: string; count: number; share: number }[] {
  const total = Object.values(causes).reduce((a, b) => a + b, 0);
  return Object.entries(causes)
    .map(([cause, count]) => ({ cause, count, share: total > 0 ? count / total : 0 }))
    .sort((a, b) => b.count - a.count || a.cause.localeCompare(b.cause));
}

function el(tag: string, attrs: Record<string, string | number>, text?: string): SVGElement {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  if (text !== undefined) e.textContent = text;
  return e;
}

const LABEL_W = 130;
const W = 520;
const ROW = 26;

/** Horizontal rate bars with CI whiskers and a dashed fair-baseline line. */
export function rateChart(rows: { label: string; stat: RateStat }[], title: string): SVGElement {
  const max = rateAxisMax(rows.map((r) => r.stat));
  const plot = W - LABEL_W - 50;
  const x = (f: number) => LABEL_W + (f / max) * plot;
  const svg = el('svg', { viewBox: `0 0 ${W} ${rows.length * ROW + 24}`, class: 'lab-chart', role: 'img', 'aria-label': title });
  rows.forEach(({ label, stat }, i) => {
    const b = rateBar(stat);
    const y = i * ROW + 14;
    svg.append(el('text', { x: 0, y: y + 4, class: 'lab-lbl' }, label));
    svg.append(el('rect', { x: LABEL_W, y: y - 6, width: Math.max(0, x(b.rate) - LABEL_W), height: 12, class: `lab-bar ${stat.significance}` }));
    svg.append(el('line', { x1: x(b.lo), x2: x(b.hi), y1: y, y2: y, class: 'lab-ci' }));
    svg.append(el('line', { x1: x(b.lo), x2: x(b.lo), y1: y - 5, y2: y + 5, class: 'lab-ci' }));
    svg.append(el('line', { x1: x(b.hi), x2: x(b.hi), y1: y - 5, y2: y + 5, class: 'lab-ci' }));
    svg.append(el('text', { x: x(b.hi) + 6, y: y + 4, class: 'lab-val' }, pct(stat.rate)));
  });
  const base = rows.find((r) => r.stat.baseline !== null)?.stat.baseline;
  if (base !== null && base !== undefined) {
    const bx = x(clamp01(base));
    svg.append(el('line', { x1: bx, x2: bx, y1: 0, y2: rows.length * ROW + 4, class: 'lab-base' }));
    svg.append(el('text', { x: bx, y: rows.length * ROW + 18, class: 'lab-lbl mid' }, `uczciwie ${pct(base, 0)}`));
  }
  return svg;
}

/** Mean score bars with CI whiskers; the bar is split by category when `stack` has data. */
export function meanChart(
  rows: { label: string; mean: MeanStat; stack: Record<string, number> }[],
  colors: string[],
  title: string,
): SVGElement {
  const axisMax = Math.max(1, ...rows.map((r) => r.mean.mean + r.mean.ci_half)) * 1.05;
  const plot = W - LABEL_W - 50;
  const x = (v: number) => LABEL_W + (v / axisMax) * plot;
  const svg = el('svg', { viewBox: `0 0 ${W} ${rows.length * ROW + 8}`, class: 'lab-chart', role: 'img', 'aria-label': title });
  rows.forEach(({ label, mean, stack }, i) => {
    const y = i * ROW + 14;
    svg.append(el('text', { x: 0, y: y + 4, class: 'lab-lbl' }, label));
    const { segments, total } = stackSegments(stack);
    const scale = total > 0 ? mean.mean / total : 0;
    if (segments.length && scale > 0) {
      segments.forEach((s, k) => {
        const x0 = x(s.start * scale);
        const x1 = x((s.start + s.value) * scale);
        svg.append(el('rect', { x: x0, y: y - 6, width: Math.max(0, x1 - x0), height: 12, fill: colors[k % colors.length], class: 'lab-seg' }));
      });
    } else {
      svg.append(el('rect', { x: LABEL_W, y: y - 6, width: Math.max(0, x(Math.max(0, mean.mean)) - LABEL_W), height: 12, class: 'lab-bar none' }));
    }
    svg.append(el('line', { x1: x(mean.mean - mean.ci_half), x2: x(mean.mean + mean.ci_half), y1: y, y2: y, class: 'lab-ci' }));
    svg.append(el('text', { x: x(mean.mean + mean.ci_half) + 6, y: y + 4, class: 'lab-val' }, num(mean.mean)));
  });
  return svg;
}

/** Column histogram. */
export function histChart(hist: Histogram, title: string): SVGElement {
  const bins = histBins(hist);
  const max = Math.max(1, ...bins.map((b) => b.count));
  const bw = (W - 20) / Math.max(1, bins.length);
  const H = 120;
  const svg = el('svg', { viewBox: `0 0 ${W} ${H + 22}`, class: 'lab-chart', role: 'img', 'aria-label': title });
  bins.forEach((b, i) => {
    const ht = (b.count / max) * H;
    svg.append(el('rect', { x: 10 + i * bw + 1, y: H - ht, width: Math.max(1, bw - 2), height: ht, class: 'lab-bar none' }));
  });
  if (bins.length) {
    svg.append(el('text', { x: 10, y: H + 16, class: 'lab-lbl' }, String(bins[0].from)));
    svg.append(el('text', { x: W - 10, y: H + 16, class: 'lab-lbl end' }, String(bins[bins.length - 1].to)));
  }
  return svg;
}
