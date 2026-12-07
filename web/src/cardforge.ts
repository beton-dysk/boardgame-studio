// card-forge graphics: the embeddable module of the card-forge site
// (docs/embed.md in the card-forge repository). Nothing of the art, names or
// photos is part of this repository; they only arrive at runtime. When
// card-forge cannot be reached, every renderer falls back to plain text.

import { activeCards } from './data';
import { buildCardIndex, chooseDecks, type DeckCard, type DeckSet } from './theme';
import type { CardDef } from './types';

/** card-forge site root, overridable at build time with VITE_CARD_FORGE_URL. */
export const CARD_FORGE_URL = withSlash(
  (import.meta.env.VITE_CARD_FORGE_URL as string | undefined) || 'https://card-forge.osabosa.pl/',
);

const LOAD_TIMEOUT_MS = 10_000;

function withSlash(url: string): string {
  return url.endsWith('/') ? url : `${url}/`;
}

// The subset of the embed API this client uses.
interface CfDeck {
  styles: { id: string; label: string }[];
  style: string | null;
  cards: DeckCard[];
}
interface CfLibrary {
  deck(id: string, style?: string): Promise<CfDeck>;
  render(
    container: HTMLElement,
    opts: { deck: string; card: string; style?: string; back?: boolean; mode?: string },
  ): Promise<{ report: unknown }>;
}
interface CfModule {
  loadLibrary(opts?: { base?: string; published?: boolean }): Promise<CfLibrary>;
}

export interface Forge {
  lib: CfLibrary;
  styles: { id: string; label: string }[];
  decks: DeckSet;
  /** Engine card id → deck card of `decks.cards`, for the active card list. */
  readonly cardIndex: Map<number, DeckCard>;
}

let loading: Promise<Forge | null> | null = null;

function timeout<T>(ms: number): Promise<T> {
  return new Promise((_, reject) => setTimeout(() => reject(new Error('timeout')), ms));
}

async function load(): Promise<Forge | null> {
  try {
    const mod = (await Promise.race([
      import(/* @vite-ignore */ `${CARD_FORGE_URL}embed/card-forge.js`),
      timeout(LOAD_TIMEOUT_MS),
    ])) as CfModule;
    const lib = await Promise.race([mod.loadLibrary({ base: CARD_FORGE_URL }), timeout<CfLibrary>(LOAD_TIMEOUT_MS)]);
    const { decks, cards } = await chooseDecks((id) => lib.deck(id));
    let indexed: CardDef[] | null = null;
    let index = new Map<number, DeckCard>();
    return {
      lib,
      decks,
      styles: cards.styles,
      get cardIndex() {
        // Rebuilt when the server's card list replaces the active one.
        if (indexed !== activeCards()) {
          indexed = activeCards();
          index = buildCardIndex(indexed, cards.cards);
        }
        return index;
      },
    };
  } catch (err) {
    console.warn('card-forge unavailable, using the text rendering', err);
    return null;
  }
}

/** Load card-forge once; resolves to null when it is unreachable. */
export function forge(): Promise<Forge | null> {
  loading ??= load();
  return loading;
}

// Rendered elements are kept per deck/card/style and moved back into the page
// on the next render, so a redraw of the table does not redraw every card.
const cache = new Map<string, HTMLElement[]>();

/**
 * A container element that shows the card-forge card, or `fallback()` while
 * loading and when the render fails. Elements are reused across redraws
 * (the page is cleared before each redraw, which frees them).
 */
export function cfCard(
  f: Forge | null,
  opts: { deck: string; card: string | undefined; style: string; className: string },
  fallback: () => HTMLElement,
): HTMLElement {
  if (!f || !opts.card) return wrapFallback(opts.className, fallback());
  const key = `${opts.deck}|${opts.card}|${opts.style}|${opts.className}`;
  const pool = cache.get(key) ?? [];
  cache.set(key, pool);
  const free = pool.find((el) => !el.isConnected);
  if (free) return free;
  const el = document.createElement('div');
  el.className = `cf ${opts.className}`;
  el.append(fallback());
  pool.push(el);
  // render() replaces the content and may measure text, so it draws into
  // the element itself (attached by the caller right after this returns).
  f.lib
    .render(el, { deck: opts.deck, card: opts.card, style: opts.style || undefined, mode: 'trim' })
    .catch((err) => {
      console.warn(`card-forge render failed: ${opts.deck}/${opts.card}`, err);
      el.replaceChildren(fallback());
    });
  return el;
}

function wrapFallback(className: string, inner: HTMLElement): HTMLElement {
  const el = document.createElement('div');
  el.className = `cf ${className}`;
  el.append(inner);
  return el;
}
