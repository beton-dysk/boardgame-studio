// Turn the server's legal moves into per-card choices for the UI. Pure.

import type { LegalMove, Move } from './types';

export type BuildMove = Extract<LegalMove, { kind: 'build' }>;
export type WonderMove = Extract<LegalMove, { kind: 'wonder' }>;
export type DiscardMove = Extract<LegalMove, { kind: 'discard' }>;
export type BuildDiscardMove = Extract<LegalMove, { kind: 'build_discard' }>;

/** Everything one card can be used for in this step. */
export interface CardChoices {
  card: number;
  /** Build options, cheapest first; chain and free builds come first. */
  build: BuildMove[];
  /** Wonder stage options, cheapest first. */
  wonder: WonderMove[];
  discard: DiscardMove | null;
  /** Build from the discard pile (wonder power). */
  buildDiscard: BuildDiscardMove | null;
}

/** How a card can be built, for the badge on the card. */
export type BuildStatus = 'chain' | 'free' | 'paid' | 'trade' | 'none';

const PAY_ORDER = { chain: 0, free: 1, trade: 2 } as const;

function emptyChoices(card: number): CardChoices {
  return { card, build: [], wonder: [], discard: null, buildDiscard: null };
}

/**
 * Group legal moves by card. Cards listed in `cards` (e.g. the hand) are
 * always present, in that order, even without any move; cards that only
 * appear in moves (e.g. the discard pile) follow in move order.
 */
export function choicesByCard(legal: readonly LegalMove[], cards: readonly number[] = []): Map<number, CardChoices> {
  const out = new Map<number, CardChoices>();
  for (const c of cards) out.set(c, emptyChoices(c));
  for (const m of legal) {
    let ch = out.get(m.card);
    if (!ch) {
      ch = emptyChoices(m.card);
      out.set(m.card, ch);
    }
    switch (m.kind) {
      case 'build':
        ch.build.push(m);
        break;
      case 'wonder':
        ch.wonder.push(m);
        break;
      case 'discard':
        ch.discard = m;
        break;
      case 'build_discard':
        ch.buildDiscard = m;
        break;
    }
  }
  for (const ch of out.values()) {
    ch.build.sort((a, b) => PAY_ORDER[a.pay] - PAY_ORDER[b.pay] || a.coins - b.coins || a.left - b.left);
    ch.wonder.sort((a, b) => a.coins - b.coins || a.left - b.left);
  }
  return out;
}

export function buildStatus(ch: CardChoices): BuildStatus {
  const best = ch.build[0];
  if (!best) return 'none';
  if (best.pay === 'chain') return 'chain';
  if (best.pay === 'free') return 'free';
  if (best.left === 0 && best.right === 0) return 'paid';
  return 'trade';
}

/** The move without its `coins` field, as sent in `act`. */
export function toMove(m: LegalMove | Move): Move {
  switch (m.kind) {
    case 'build':
      return { kind: 'build', card: m.card, pay: m.pay, left: m.left, right: m.right };
    case 'wonder':
      return { kind: 'wonder', card: m.card, left: m.left, right: m.right };
    case 'discard':
      return { kind: 'discard', card: m.card };
    case 'build_discard':
      return { kind: 'build_discard', card: m.card };
  }
}

/** Same move, ignoring `coins` and missing `left`/`right` (= 0). */
export function sameMove(a: Move | LegalMove | null, b: Move | LegalMove | null): boolean {
  if (!a || !b) return false;
  const x = toMove(a);
  const y = toMove(b);
  if (x.kind !== y.kind || x.card !== y.card) return false;
  if (x.kind === 'build' && y.kind === 'build') {
    return x.pay === y.pay && (x.left ?? 0) === (y.left ?? 0) && (x.right ?? 0) === (y.right ?? 0);
  }
  if (x.kind === 'wonder' && y.kind === 'wonder') {
    return (x.left ?? 0) === (y.left ?? 0) && (x.right ?? 0) === (y.right ?? 0);
  }
  return true;
}

function tradeText(left: number, right: number): string {
  const parts: string[] = [];
  if (left) parts.push(`${left} dla lewego`);
  if (right) parts.push(`${right} dla prawego`);
  return parts.join(', ');
}

/** Polish button label of a move. */
export function moveLabel(m: LegalMove): string {
  switch (m.kind) {
    case 'build': {
      if (m.pay === 'chain') return 'Zbuduj za darmo (łańcuch)';
      if (m.pay === 'free') return 'Zbuduj za darmo (moc cudu, raz na epokę)';
      if (m.coins === 0) return 'Zbuduj (bez opłat)';
      const trade = tradeText(m.left, m.right);
      return trade ? `Zbuduj za ${m.coins} 💰 (${trade})` : `Zbuduj za ${m.coins} 💰`;
    }
    case 'wonder': {
      if (m.coins === 0) return 'Etap cudu (bez opłat)';
      const trade = tradeText(m.left, m.right);
      return trade ? `Etap cudu za ${m.coins} 💰 (${trade})` : `Etap cudu za ${m.coins} 💰`;
    }
    case 'discard':
      return 'Odrzuć za 3 💰';
    case 'build_discard':
      return 'Zbuduj z odrzuconych (za darmo)';
  }
}

/** Short Polish description of a chosen move, e.g. for the "your choice" bar. */
export function chosenText(m: Move): string {
  switch (m.kind) {
    case 'build':
      return m.pay === 'trade' ? 'budowa' : 'budowa za darmo';
    case 'wonder':
      return 'etap cudu';
    case 'discard':
      return 'odrzucenie za 3 💰';
    case 'build_discard':
      return 'budowa z odrzuconych';
  }
}
