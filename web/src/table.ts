// The civ-draft table: status bar, neighbours, hand (or the discard pile in the
// build-from-discard step), the choice sheet, the own city, a collapsible
// players/help panel and the final scores. Everything shown comes from the
// seat's own view.
//
// Two layouts share the same DOM (see `main.civ` in style.css): landscape
// screens get a full-screen table (neighbours at the sides, hand strip in the
// middle, own city at the bottom, side panel on the right); phones get a
// compact stack.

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

/** Landscape screens get the full-screen table. Keep in sync with the `@media` rules in style.css. */
export const WIDE_QUERY = '(min-width: 900px) and (min-height: 560px)';

export function wideTable(): boolean {
  return window.matchMedia(WIDE_QUERY).matches;
}

/** The side panel stays open across redraws; null = not decided yet (open on very wide screens). */
let sideOpen: boolean | null = null;

function isSideOpen(): boolean {
  if (sideOpen === null) sideOpen = wideTable() && window.innerWidth >= 1700;
  return sideOpen;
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

  const centre = h('div.centre');
  const others = v.players.map((_, i) => i).filter((i) => i !== me && i !== left && i !== right);
  if (others.length) {
    centre.append(h('section.others', others.map((i) => neighbourView(ctx, i, 'other'))));
  }
  if (ctx.over) {
    centre.append(scoresView(ctx));
  } else {
    const title = fromDiscard ? 'Odrzucone' : v.phase === 'SeventhCard' && acting ? 'Ostatnia karta' : `Ręka · ${v.hand.length}`;
    const dir = v.age === 2 ? '→' : '←';
    centre.append(
      h(
        'section.hand-box',
        h(
          'h3',
          title,
          h('span.pass', { title: v.age === 2 ? 'Karty idą w prawo' : 'Karty idą w lewo' }, ` ${dir}`),
          fromDiscard ? h('span.hint', ' wybierz jedną do darmowej budowy') : null,
        ),
        pickCards.length
          ? h(
              'div.hand',
              pickCards.map((id) => handCard(ctx, choices.get(id)!, acting)),
            )
          : h('p.hint', 'Brak kart.'),
      ),
    );
  }

  const main = h(
    `main.table.civ${isSideOpen() ? '' : '.side-closed'}`,
    statusView(ctx),
    h('div.nbs', neighbourView(ctx, left, 'left'), neighbourView(ctx, right, 'right')),
    centre,
    ownView(ctx, v.players[me]),
    sideView(ctx),
  );
  if (ctx.selected !== null) main.append(sheetView(ctx, choices.get(ctx.selected) ?? null));
  return main;
}

function statusView(ctx: TableCtx): HTMLElement {
  const { state } = ctx;
  const v = state.view;
  const waiting = state.waiting.filter((s) => s !== v.player).map((s) => ctx.name(s));
  let text: string;
  let tip = '';
  if (ctx.over) {
    const me = v.player;
    text = ctx.over.winners.includes(me)
      ? 'Wygrywasz! 🏆'
      : `Wygrywa: ${ctx.over.winners.map((w) => ctx.name(w)).join(', ')} 🏆`;
  } else if (state.legal.length === 0) {
    text = v.to_act.length ? 'Wybierają inni…' : 'Czekamy…';
  } else if (state.chosen) {
    const c = state.chosen;
    text = `✓ ${cardName(ctx.look, c.card)} · ${chosenText(c)}`;
    tip = 'Możesz zmienić wybór, dopóki inni wybierają.';
  } else if (v.phase === 'DiscardBuild') {
    text = 'Wybierz kartę z odrzuconych';
    tip = 'Zbudujesz ją za darmo.';
  } else if (v.phase === 'SeventhCard') {
    text = 'Zagraj ostatnią kartę epoki';
  } else {
    text = 'Wybierz kartę';
  }
  return h(
    `section.status${!ctx.over && state.legal.length && !state.chosen ? '.your-turn' : ''}`,
    h('span.phase', PHASE_TEXT[v.phase]),
    h('span.status-text', { title: tip }, text),
    waiting.length && !ctx.over ? h('span.waiting', { title: 'Wybierają jeszcze' }, `⏳ ${waiting.join(', ')}`) : null,
  );
}

const BADGE: Record<string, { text: (ch: CardChoices) => string; tip: string }> = {
  chain: { text: () => '⛓ za darmo', tip: 'Łańcuch: budujesz za darmo' },
  free: { text: () => 'za darmo', tip: 'Darmowa budowa' },
  paid: { text: (ch) => (ch.build[0].coins ? `${ch.build[0].coins} 💰` : '✓ budowa'), tip: 'Możesz zbudować' },
  trade: { text: (ch) => `${ch.build[0].coins} 💰 handel`, tip: 'Budowa z dokupieniem surowców u sąsiadów' },
  none: { text: () => '✕', tip: 'Nie zbudujesz tej karty' },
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
          ch.buildDiscard
            ? h('span.badge.ok', { title: 'Darmowa budowa z odrzuconych' }, 'za darmo')
            : h(`span.badge.b-${status}`, { title: BADGE[status].tip }, BADGE[status].text(ch)),
          ch.wonder.length ? h('span.badge.b-wonder', { title: 'Możesz użyć do budowy cudu' }, '🏛') : null,
        )
      : null,
    isChosen ? h('div.chosen-mark', { title: 'Twój wybór' }, '✓') : null,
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

/** The built cards of a player, grouped by category (a chip per card). */
function builtGroups(ctx: TableCtx, p: PublicPlayer): Node[] {
  const groups = [...builtByCategory(p)].filter(([, ids]) => ids.length);
  return groups.length
    ? groups.map(([cat, ids]) =>
        h('div.built-group', h('h4', h(`span.dot.cat-${cat}`), `${CATEGORY_LABEL[cat]} · ${ids.length}`), chips(ctx, ids)),
      )
    : [h('p.hint', 'Brak budynków.')];
}

function neighbourView(ctx: TableCtx, seat: number, where: 'left' | 'right' | 'other'): HTMLElement {
  const p = ctx.state.view.players[seat];
  const w = wonder(p.wonder);
  const total = w.sides[p.side].stages.length;
  const label = where === 'left' ? '← Lewy' : where === 'right' ? 'Prawy →' : '';
  const waiting = ctx.state.waiting.includes(seat);
  const score = ctx.over?.scores[seat]?.total;
  // Neighbours at the sides of a wide table have room for their buildings; the rest folds them away.
  const open = where !== 'other' && wideTable();
  return h(
    `div.nb.nb-${where}${waiting ? '.acting' : ''}`,
    h(
      'div.nb-head',
      label ? h('span.nb-side', label) : null,
      h('b', ctx.name(seat)),
      waiting ? h('span.thinking', { title: 'wybiera' }, '…') : null,
      score !== undefined ? h('span.badge', { title: 'Punkty zwycięstwa' }, `${score} PZ`) : null,
    ),
    h(
      'div.nb-stats',
      h('span', { title: 'Monety' }, `💰 ${p.coins}`),
      h('span', { title: 'Tarcze' }, `⚔ ${shields(p)}`),
      h('span', { title: 'Etapy cudu' }, `🏛 ${p.stages_built}/${total}`),
      h('span', { title: 'Zwycięstwa i porażki wojenne' }, `🎖 +${p.military_victories}${p.defeats ? ` −${p.defeats}` : ''}`),
    ),
    h('div.nb-prod', { title: 'Produkcja' }, production(p).map((r) => h('span.res', r))),
    open
      ? h('div.nb-built', builtGroups(ctx, p))
      : panel(`nb-${seat}`, [countsView(p)], () => (p.built.length ? builtGroups(ctx, p) : [h('p.hint', 'Brak budynków.')])),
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
  return h(
    'section.own',
    h(
      'div.own-board',
      h('h3', `Twoje miasto · ${ctx.name(v.player)}`),
      wonderView(ctx.look, p.wonder, p.side, p.stages_built),
      h(
        'div.stages',
        stages.map((_, i) =>
          h(`span.stage${i < p.stages_built ? '.built' : ''}`, `${['I', 'II', 'III', 'IV'][i]}${i < p.stages_built ? ' ✓' : ''}`),
        ),
      ),
      h(
        'div.stage-info',
        next ? h('span.hint', { title: 'Koszt następnego etapu cudu' }, `→ ${costText(next.cost)}`) : null,
        hasFreeBuild
          ? h(
              'span.hint',
              { title: 'Darmowa budowa raz na epokę' },
              p.free_build_used_age === v.age ? ' · 🆓 użyta' : ' · 🆓 dostępna',
            )
          : null,
      ),
    ),
    h(
      'div.own-mid',
      h(
        'div.own-stats',
        h('div.stat', h('span.stat-label', { title: 'Monety' }, `💰 ${p.coins}`), tokensView(ctx.look, coinTokens(p.coins))),
        h(
          'div.stat',
          h('span.stat-label', { title: 'Tarcze' }, `⚔ ${shields(p)}`),
          tokensView(ctx.look, militaryTokens(p.military_victories, p.defeats)),
        ),
      ),
      h('div.nb-prod', h('span.stat-label', 'Prod.'), production(p).map((r) => h('span.res', r))),
    ),
    h('div.built', builtGroups(ctx, p)),
  );
}

/** The collapsible side panel: all players at a glance, plus a legend. */
function sideView(ctx: TableCtx): HTMLElement {
  const v = ctx.state.view;
  const me = v.player;
  const n = v.num_players;
  const side = h('aside.side');
  const body = h('div.side-body');
  const toggle = h(
    'button.side-toggle',
    {
      type: 'button',
      'aria-label': 'Gracze i legenda',
      title: 'Gracze i legenda',
      onclick: () => {
        sideOpen = !isSideOpen();
        side.classList.toggle('open', sideOpen);
        side.closest('main')?.classList.toggle('side-closed', !sideOpen);
        toggle.setAttribute('aria-expanded', String(sideOpen));
      },
    },
    h('span.side-ico', '👥'),
    h('span.side-label', 'Gracze'),
  );
  body.append(
    h(
      'table.players',
      h(
        'thead',
        h(
          'tr',
          h('th', ''),
          h('th', { title: 'Monety' }, '💰'),
          h('th', { title: 'Tarcze' }, '⚔'),
          h('th', { title: 'Etapy cudu' }, '🏛'),
          h('th', { title: 'Zwycięstwa / porażki' }, '🎖'),
          h('th', { title: 'Zbudowane karty' }, '🏘'),
        ),
      ),
      h(
        'tbody',
        v.players.map((p, i) => {
          const total = wonder(p.wonder).sides[p.side].stages.length;
          const pos = i === me ? '' : i === (me + 1) % n ? ' ←' : i === (me + n - 1) % n ? ' →' : '';
          return h(
            `tr${i === me ? '.me' : ''}`,
            h('th', ctx.name(i), h('span.nb-side', pos), ctx.state.waiting.includes(i) ? h('span.thinking', ' …') : null),
            h('td', String(p.coins)),
            h('td', String(shields(p))),
            h('td', `${p.stages_built}/${total}`),
            h('td', `+${p.military_victories}${p.defeats ? ` −${p.defeats}` : ''}`),
            h('td', String(p.built.length)),
          );
        }),
      ),
    ),
    h(
      'details.help',
      h('summary', '? Legenda'),
      h(
        'ul',
        h('li', '💰 monety · ⚔ tarcze · 🏛 etapy cudu'),
        h('li', '🎖 zwycięstwa i porażki wojenne'),
        h('li', '← → kierunek, w którym idą karty'),
        h('li', '⛓ łańcuch: budowa za darmo'),
        h('li', '… gracz jeszcze wybiera'),
        h('li', 'Dotknij karty, żeby zobaczyć ruchy.'),
      ),
    ),
  );
  side.classList.toggle('open', isSideOpen());
  toggle.setAttribute('aria-expanded', String(isSideOpen()));
  side.append(toggle, body);
  return side;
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
    h('h2', 'Wyniki'),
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
