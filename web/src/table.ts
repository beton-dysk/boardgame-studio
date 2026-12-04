// The game table, mobile-first: status, neighbours, hand (or the discard
// pile in the build-from-discard step), the choice sheet, the own board and
// the final scores. Everything shown comes from the seat's own view.

import { buildStatus, choicesByCard, chosenText, moveLabel, sameMove, toMove, type CardChoices } from './actions';
import { builtByCategory, card, CATEGORY_LABEL, costText, production, shields, wonder } from './data';
import { h } from './dom';
import { cardName, cardView, tokensView, wonderView, type Look } from './graphics';
import { coinTokens, militaryTokens } from './theme';
import type { LegalMove, Move, PublicPlayer, ScoreBreakdown, StateMsg } from './types';

export interface TableCtx {
  look: Look;
  state: StateMsg;
  over: { scores: ScoreBreakdown[]; winners: number[] } | null;
  /** Card shown in the sheet (a choice in the hand or discard, or any card to look at). */
  selected: number | null;
  name(seat: number): string;
  select(card: number | null): void;
  act(move: Move): void;
  newGame(): void;
}

const PHASE_TEXT = {
  Draft: 'Wybór karty',
  SeventhCard: 'Siódma karta',
  DiscardBuild: 'Budowa z odrzuconych',
  Over: 'Koniec gry',
} as const;

// <details> panels that the player opened stay open across redraws.
const openPanels = new Set<string>();

function panel(id: string, summary: Node[], body: () => Node[]): HTMLElement {
  const d = h('details', { open: openPanels.has(id) }, h('summary', summary)) as HTMLDetailsElement;
  d.addEventListener('toggle', () => {
    if (d.open) {
      openPanels.add(id);
      if (d.childElementCount === 1) d.append(...body());
    } else openPanels.delete(id);
  });
  if (d.open) d.append(...body());
  return d;
}

export function renderTable(ctx: TableCtx): HTMLElement {
  const { state } = ctx;
  const v = state.view;
  const me = v.player;
  const n = v.num_players;
  const left = (me + 1) % n;
  const right = (me + n - 1) % n;
  const acting = state.legal.length > 0;
  const fromDiscard = v.phase === 'DiscardBuild' && acting;
  const pickCards = fromDiscard ? (v.discard ?? []) : v.hand;
  const choices = choicesByCard(state.legal, pickCards);

  const main = h('main.table');
  if (ctx.over) main.append(scoresView(ctx));
  else main.append(statusView(ctx));

  main.append(
    h('section.neighbours', neighbourView(ctx, left, 'left'), neighbourView(ctx, right, 'right')),
  );

  if (!ctx.over) {
    const title = fromDiscard
      ? 'Odrzucone karty: wybierz jedną do darmowej budowy'
      : v.phase === 'SeventhCard' && acting
        ? 'Ostatnia karta epoki'
        : `Twoja ręka (${v.hand.length})`;
    main.append(
      h(
        'section.hand-box',
        h('h3', title, h('span.pass', v.age === 2 ? ' · karty idą w prawo →' : ' · ← karty idą w lewo')),
        pickCards.length
          ? h(
              'div.hand',
              pickCards.map((id) => handCard(ctx, choices.get(id)!, acting)),
            )
          : h('p.hint', 'Brak kart.'),
      ),
    );
  }

  main.append(ownView(ctx, v.players[me]));
  const others = v.players.map((_, i) => i).filter((i) => i !== me && i !== left && i !== right);
  if (others.length) {
    main.append(
      h(
        'section.others',
        h('h3', 'Pozostali gracze'),
        others.map((i) => neighbourView(ctx, i, 'other')),
      ),
    );
  }
  if (ctx.selected !== null) main.append(sheetView(ctx, choices.get(ctx.selected) ?? null));
  return main;
}

function statusView(ctx: TableCtx): HTMLElement {
  const { state } = ctx;
  const v = state.view;
  const waiting = state.waiting.filter((s) => s !== v.player).map((s) => ctx.name(s));
  let text: string;
  if (state.legal.length === 0) {
    text = v.to_act.length ? 'Teraz wybierają inni gracze.' : 'Czekamy…';
  } else if (state.chosen) {
    const c = state.chosen;
    text = `Twój wybór: ${cardName(ctx.look, c.card)} (${chosenText(c)}). Możesz go zmienić, dopóki inni wybierają.`;
  } else if (v.phase === 'DiscardBuild') {
    text = 'Wybierz kartę z odrzuconych, zbudujesz ją za darmo.';
  } else if (v.phase === 'SeventhCard') {
    text = 'Zagraj ostatnią kartę epoki.';
  } else {
    text = 'Wybierz kartę z ręki.';
  }
  return h(
    `section.status${state.legal.length && !state.chosen ? '.your-turn' : ''}`,
    h('div.phase', PHASE_TEXT[v.phase]),
    h('div.status-text', text),
    waiting.length ? h('div.waiting', `Wybierają jeszcze: ${waiting.join(', ')}`) : null,
  );
}

const BADGE: Record<string, (ch: CardChoices) => string> = {
  chain: () => 'łańcuch: za darmo',
  free: () => 'darmowa budowa',
  paid: (ch) => (ch.build[0].coins ? `${ch.build[0].coins} 💰` : 'do zbudowania'),
  trade: (ch) => `handel: ${ch.build[0].coins} 💰`,
  none: () => 'nie zbudujesz',
};

function handCard(ctx: TableCtx, ch: CardChoices, acting: boolean): HTMLElement {
  const status = buildStatus(ch);
  const chosen = ctx.state.chosen;
  const isChosen = chosen !== null && chosen.card === ch.card;
  return h(
    `button.hand-card${isChosen ? '.chosen' : ''}`,
    {
      type: 'button',
      onclick: () => ctx.select(ch.card),
      'aria-label': cardName(ctx.look, ch.card),
    },
    cardView(ctx.look, ch.card),
    acting
      ? h(
          'div.badges',
          ch.buildDiscard ? h('span.badge.ok', 'za darmo') : h(`span.badge.b-${status}`, BADGE[status](ch)),
          ch.wonder.length ? h('span.badge.b-wonder', 'cud') : null,
        )
      : null,
    isChosen ? h('div.chosen-mark', '✓ wybrana') : null,
  );
}

function sheetView(ctx: TableCtx, ch: CardChoices | null): HTMLElement {
  const id = ctx.selected!;
  const chosen = ctx.state.chosen;
  const me = ctx.state.view.players[ctx.state.view.player];
  const stages = wonder(me.wonder).sides[me.side].stages;
  const btn = (m: LegalMove, label = moveLabel(m)) =>
    h(
      `button.move${sameMove(chosen, m) ? '.chosen' : ''}`,
      { type: 'button', onclick: () => ctx.act(toMove(m)) },
      label,
      sameMove(chosen, m) ? ' ✓' : '',
    );
  const moves: HTMLElement[] = [];
  if (ch) {
    if (ch.buildDiscard) moves.push(btn(ch.buildDiscard));
    for (const m of ch.build) moves.push(btn(m));
    for (const m of ch.wonder) moves.push(btn(m, `${moveLabel(m)} · etap ${me.stages_built + 1}/${stages.length}`));
    if (ch.discard) moves.push(btn(ch.discard));
  }
  const c = card(id);
  return h(
    'div.sheet-wrap',
    h('div.sheet-backdrop', { onclick: () => ctx.select(null) }),
    h(
      'div.sheet',
      { role: 'dialog', 'aria-label': cardName(ctx.look, id) },
      h('div.sheet-card', cardView(ctx.look, id, 'card-big')),
      h('h3', cardName(ctx.look, id)),
      h('p.hint', `${CATEGORY_LABEL[c.category]} · koszt: ${costText(c.cost)}`),
      ch && ch.build.length === 0 && !ch.buildDiscard && ctx.state.legal.length
        ? h('p.hint', 'Tej karty nie możesz teraz zbudować.')
        : null,
      h('div.moves', moves),
      h('button.close', { type: 'button', onclick: () => ctx.select(null) }, 'Zamknij'),
    ),
  );
}

function chips(ctx: TableCtx, ids: number[]): HTMLElement {
  return h(
    'div.chips',
    ids.map((id) =>
      h(
        `button.chip.cat-${card(id).category}`,
        { type: 'button', onclick: () => ctx.select(id) },
        cardName(ctx.look, id),
      ),
    ),
  );
}

function countsView(p: PublicPlayer): HTMLElement {
  const groups = [...builtByCategory(p)].filter(([, ids]) => ids.length);
  return h(
    'span.counts',
    groups.length
      ? groups.map(([cat, ids]) => h(`span.count.cat-${cat}`, { title: CATEGORY_LABEL[cat] }, String(ids.length)))
      : h('span.hint', 'brak budynków'),
  );
}

function neighbourView(ctx: TableCtx, seat: number, where: 'left' | 'right' | 'other'): HTMLElement {
  const p = ctx.state.view.players[seat];
  const w = wonder(p.wonder);
  const total = w.sides[p.side].stages.length;
  const label = where === 'left' ? '← Lewy' : where === 'right' ? 'Prawy →' : '';
  const waiting = ctx.state.waiting.includes(seat);
  const score = ctx.over?.scores[seat]?.total;
  return h(
    `div.nb.nb-${where}`,
    h(
      'div.nb-head',
      label ? h('span.nb-side', label) : null,
      h('b', ctx.name(seat)),
      waiting ? h('span.thinking', { title: 'wybiera' }, '…') : null,
      score !== undefined ? h('span.badge', `${score} PZ`) : null,
    ),
    h(
      'div.nb-stats',
      h('span', `💰 ${p.coins}`),
      h('span', `⚔ ${shields(p)}`),
      h('span', `🏛 ${p.stages_built}/${total}`),
      h('span', `🎖 +${p.military_victories}${p.defeats ? ` −${p.defeats}` : ''}`),
    ),
    h('div.nb-prod', production(p).map((r) => h('span.res', r))),
    panel(`nb-${seat}`, [countsView(p)], () => {
      const groups = [...builtByCategory(p)].filter(([, ids]) => ids.length);
      return groups.length ? groups.map(([, ids]) => chips(ctx, ids)) : [h('p.hint', 'Brak budynków.')];
    }),
  );
}

function ownView(ctx: TableCtx, p: PublicPlayer): HTMLElement {
  const v = ctx.state.view;
  const w = wonder(p.wonder);
  const stages = w.sides[p.side].stages;
  const next = stages[p.stages_built];
  const hasFreeBuild = stages
    .slice(0, p.stages_built)
    .some((s) => s.effects.some((e) => e.type === 'free_build_once_per_age'));
  const groups = [...builtByCategory(p)].filter(([, ids]) => ids.length);
  return h(
    'section.own',
    h('h3', `Twoje miasto · ${ctx.name(v.player)}`),
    wonderView(ctx.look, p.wonder, p.side, p.stages_built),
    h(
      'div.stages',
      stages.map((_, i) => h(`span.stage${i < p.stages_built ? '.built' : ''}`, `${['I', 'II', 'III', 'IV'][i]}${i < p.stages_built ? ' ✓' : ''}`)),
    ),
    h(
      'div.stage-info',
      h('span', `Cud: etap ${p.stages_built}/${stages.length}`),
      next ? h('span.hint', ` · następny: ${costText(next.cost)}`) : h('span.hint', ' · ukończony'),
      hasFreeBuild
        ? h('span.hint', p.free_build_used_age === v.age ? ' · darmowa budowa wykorzystana' : ' · darmowa budowa dostępna')
        : null,
    ),
    h(
      'div.own-stats',
      h('div.stat', h('span.stat-label', `Monety: ${p.coins}`), tokensView(ctx.look, coinTokens(p.coins))),
      h(
        'div.stat',
        h('span.stat-label', `Militaria: ⚔ ${shields(p)}`),
        tokensView(ctx.look, militaryTokens(p.military_victories, p.defeats)),
      ),
    ),
    h('div.nb-prod', h('span.stat-label', 'Produkcja:'), production(p).map((r) => h('span.res', r))),
    groups.length
      ? h(
          'div.built',
          groups.map(([cat, ids]) => h('div.built-group', h('h4', `${CATEGORY_LABEL[cat]} (${ids.length})`), chips(ctx, ids))),
        )
      : h('p.hint', 'Nie masz jeszcze budynków.'),
  );
}

const SCORE_ROWS: [keyof ScoreBreakdown, string][] = [
  ['military', 'Militaria'],
  ['treasury', 'Skarbiec'],
  ['wonder', 'Cud'],
  ['civilian', 'Cywilne'],
  ['commercial', 'Handlowe'],
  ['guilds', 'Gildie'],
  ['science', 'Nauka'],
  ['total', 'Suma'],
];

function scoresView(ctx: TableCtx): HTMLElement {
  const over = ctx.over!;
  const seats = over.scores.map((_, i) => i);
  const me = ctx.state.view.player;
  return h(
    'section.scores.card-box',
    h(
      'h2',
      over.winners.includes(me)
        ? 'Wygrywasz! 🏆'
        : `Wygrywa: ${over.winners.map((w) => ctx.name(w)).join(', ')} 🏆`,
    ),
    h(
      'div.score-scroll',
      h(
        'table',
        h(
          'thead',
          h(
            'tr',
            h('th', ''),
            seats.map((s) =>
              h(`th${over.winners.includes(s) ? '.winner' : ''}${s === me ? '.me' : ''}`, ctx.name(s)),
            ),
          ),
        ),
        h(
          'tbody',
          SCORE_ROWS.map(([k, label]) =>
            h(
              `tr.row-${k}`,
              h('th', label),
              seats.map((s) => h(`td${over.winners.includes(s) ? '.winner' : ''}`, String(over.scores[s][k]))),
            ),
          ),
        ),
      ),
    ),
    h('button.primary', { type: 'button', onclick: () => ctx.newGame() }, 'Nowa gra'),
  );
}
