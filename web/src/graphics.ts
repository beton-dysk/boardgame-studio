// Cards, wonder boards and tokens: card-forge when available, else text.

import { cfCard, type Forge } from './cardforge';
import { card, CATEGORY_LABEL, costText, effectText, wonder } from './data';
import { h } from './dom';
import { romanAge, wonderCardId, type TokenStack } from './theme';

export interface Look {
  forge: Forge | null;
  style: string;
}

/** Display name of a card: the deck card's name from card-forge, else the key. */
export function cardName(look: Look, id: number): string {
  const d = look.forge?.cardIndex.get(id);
  return (typeof d?.name === 'string' && d.name) || card(id).key;
}

export function cardFallback(id: number): HTMLElement {
  const c = card(id);
  return h(
    `div.fallback.cat-${c.category}`,
    h('div.fb-cat', `${CATEGORY_LABEL[c.category]} · ${romanAge(c.age)}`),
    h('div.fb-name', c.key),
    h('div.fb-cost', `Koszt: ${costText(c.cost)}`),
    h('div.fb-effects', c.effects.map(effectText).join(' · ')),
  );
}

/** A building card (`cards` deck). */
export function cardView(look: Look, id: number, className = 'card'): HTMLElement {
  return cfCard(
    look.forge,
    { deck: look.forge?.decks.cards ?? '', card: look.forge?.cardIndex.get(id)?.id, style: look.style, className },
    () => cardFallback(id),
  );
}

/** A wonder board side (`wonders` deck). */
export function wonderView(look: Look, wonderId: number, side: number, stagesBuilt: number): HTMLElement {
  const w = wonder(wonderId);
  const stages = w.sides[side].stages;
  return cfCard(
    look.forge,
    { deck: look.forge?.decks.wonders ?? '', card: wonderCardId(w, side), style: look.style, className: 'board' },
    () =>
      h(
        'div.fallback.wonder-fb',
        h('div.fb-name', `${w.key} (${side === 1 ? 'B' : 'A'})`),
        h(
          'ol.fb-stages',
          stages.map((s, i) =>
            h(
              `li${i < stagesBuilt ? '.built' : ''}`,
              `${costText(s.cost)} → ${s.effects.map(effectText).join(', ')}`,
            ),
          ),
        ),
      ),
  );
}

const TOKEN_TEXT: Record<string, string> = {
  'coin-1': '1',
  'coin-3': '3',
  'victory-1': '+1',
  'victory-3': '+3',
  'victory-5': '+5',
  'defeat-1': '−1',
};

/** A row of token stacks (`tokens` deck), each with its count. */
export function tokensView(look: Look, stacks: TokenStack[]): HTMLElement {
  return h(
    'div.tokens',
    stacks.map((s) =>
      h(
        'span.token-stack',
        cfCard(look.forge, { deck: look.forge?.decks.tokens ?? '', card: s.token, style: look.style, className: 'token' }, () =>
          h(`span.token-fb.${s.token.split('-')[0]}`, TOKEN_TEXT[s.token] ?? s.token),
        ),
        s.count > 1 ? h('span.token-count', `×${s.count}`) : null,
      ),
    ),
  );
}
