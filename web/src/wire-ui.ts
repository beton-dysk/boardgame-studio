// DOM of the wire-coop ("Kable") game: the create-room form, the mission card
// and the table. All rules and texts live in wire.ts; this file only draws and
// wires events.

import { h } from './dom';
import { cardBlocks, missionName, playersText, sortMissions } from './games';
import type { CreateRoomReq } from './net';
import type { GameInfo, MissionInfo, Spot, WireHelper, WireMove, WireStateMsg, WireView } from './types';
import {
  announceReady,
  buildStands,
  detectorReady,
  dimmedOwn,
  equipmentHint,
  equipmentName,
  equipmentPlan,
  initialUi,
  isMarking,
  logText,
  nextStep,
  outcomeText,
  ownText,
  pickable,
  readyMove,
  ruleNotes,
  setMode,
  soloCutWires,
  spotKey,
  spotText,
  standOrder,
  stepHint,
  tapSpot,
  tokenPool,
  turnText,
  usableEquipment,
  wireText,
  type SlotModel,
  type StandModel,
  type TextCtx,
  type WireUi,
} from './wire';
import { wireChipSvg, wireDefsSvg, wireSvg } from './wire-svg';

export { initialUi };

// ---- Mission card ----

// Which side of a card is up survives redraws (the table redraws on every state).
const cardSide = new Map<string, boolean>();
let rulesOpen = false;

/** `Gracze: 2–5.` becomes a bold label and its text; other lines stay plain. */
function cardLine(line: string): HTMLElement {
  if (line.startsWith('•')) {
    const text = line.replace(/^•\s*/, '');
    const m = /^([^.:]{2,40}\.)\s+(.*)$/.exec(text);
    return h('p.mc-bullet', h('span.mc-dot', '• '), m ? [h('b', m[1] + ' '), m[2]] : text);
  }
  const m = /^([^:.]{2,24}):\s+(.*)$/.exec(line);
  return m ? h('p', h('b', `${m[1]}: `), m[2]) : h('p', line);
}

function cardFace(side: 'front' | 'back', m: MissionInfo, text: string): HTMLElement {
  return h(
    `div.mc-face.${side}`,
    { 'aria-hidden': 'false' },
    h(
      'div.mc-head',
      h('span.mc-no', `Misja ${m.number}`),
      h('span.mc-side', side === 'front' ? 'awers · przygotowanie' : 'rewers · pełne zasady'),
    ),
    h('h3.mc-title', m.title),
    cardBlocks(text).map((b) =>
      h('div.mc-block', b.heading ? h('h4', b.heading) : null, b.lines.map(cardLine)),
    ),
  );
}

/**
 * A mission card: the front (short setup) and the back (the full rules in plain
 * Polish). Tapping the card turns it over; `scope` keeps the side per place.
 */
export function missionCard(m: MissionInfo, scope: string): HTMLElement {
  const key = `${scope}:${m.id}`;
  const card = h(
    `div.mission-card${cardSide.get(key) ? '.flipped' : ''}`,
    { 'data-mission': m.id, 'data-side': cardSide.get(key) ? 'back' : 'front' },
    cardFace('front', m, m.card.front),
    cardFace('back', m, m.card.back),
  );
  const turn = () => {
    const flipped = !cardSide.get(key);
    cardSide.set(key, flipped);
    card.classList.toggle('flipped', flipped);
    card.dataset.side = flipped ? 'back' : 'front';
    button.textContent = flipped ? 'Pokaż awers' : 'Pokaż rewers (pełne zasady)';
    // Restart the turn animation.
    card.classList.remove('turn');
    void card.offsetWidth;
    card.classList.add('turn');
  };
  card.addEventListener('click', turn);
  const button = h(
    'button',
    { type: 'button', class: 'mc-turn', onclick: turn },
    cardSide.get(key) ? 'Pokaż awers' : 'Pokaż rewers (pełne zasady)',
  );
  // The button sits outside the card, so a tap on it must not turn the card twice.
  return h('div.mc-wrap', card, h('div.mc-actions', button, h('span.hint', 'Dotknij karty, aby ją obrócić.')));
}

// ---- Create-room form ----

// Form state survives redraws, like the civ-draft form.
const form = {
  seats: 3,
  bots: new Set([1, 2, 3, 4]),
  mission: '',
  equipment: new Set<string>(),
};

export interface WireFormCtx {
  /** The wire-coop entry of `GET /api/games`, or null while loading or when it failed. */
  game: GameInfo | null;
  loadFailed: boolean;
  nameInput: HTMLInputElement;
  /** Creates the room and opens it (throws with a message to show). */
  create(req: CreateRoomReq, name: string): Promise<void>;
  reload(): void;
}

function missionList(game: GameInfo): MissionInfo[] {
  return sortMissions(game.options.missions ?? []);
}

export function wireCreateForm(ctx: WireFormCtx): HTMLElement {
  const game = ctx.game;
  if (!game) {
    return h(
      'section.card-box',
      h('h2', 'Nowa gra'),
      ctx.loadFailed
        ? [h('p.error', 'Nie udało się wczytać misji z serwera.'), h('button', { onclick: ctx.reload }, 'Spróbuj ponownie')]
        : h('p.hint', 'Wczytywanie misji…'),
    );
  }
  const missions = missionList(game);
  if (!missions.some((m) => m.id === form.mission)) form.mission = game.options.default_mission ?? missions[0]?.id ?? '';
  const mission = missions.find((m) => m.id === form.mission);
  const range = mission?.players ?? game.players;
  form.seats = Math.min(range.max, Math.max(range.min, form.seats));
  const allCards = game.options.equipment ?? [];
  for (const id of [...form.equipment]) if (!allCards.some((c) => c.id === id)) form.equipment.delete(id);

  const error = h('p.error');
  const seatList = h('div.seat-pick');
  const drawSeats = () => {
    seatList.replaceChildren(
      ...Array.from({ length: form.seats }, (_, i) =>
        i === 0
          ? h('div.seat-opt', h('span', 'Miejsce 1'), h('b', 'Ty'))
          : h(
              'label.seat-opt',
              h('span', `Miejsce ${i + 1}`),
              h(
                'span.toggle',
                h('input', {
                  type: 'checkbox',
                  checked: form.bots.has(i),
                  onchange: (e: Event) => {
                    if ((e.target as HTMLInputElement).checked) form.bots.add(i);
                    else form.bots.delete(i);
                  },
                }),
                ' bot',
              ),
            ),
      ),
    );
  };
  drawSeats();

  const redraw = () => ctx.reload();
  return h(
    'form.card-box.wire-form',
    {
      onsubmit: async (e: Event) => {
        e.preventDefault();
        error.textContent = '';
        const bots = [...form.bots].filter((b) => b > 0 && b < form.seats).sort((a, b) => a - b);
        // Cards keep the order of the server's list.
        const equipment = allCards.filter((c) => form.equipment.has(c.id)).map((c) => c.id);
        try {
          await ctx.create(
            { game: 'wire-coop', seats: form.seats, bots, config: { mission: form.mission, equipment } },
            ctx.nameInput.value.trim(),
          );
        } catch (err) {
          error.textContent = `Nie udało się utworzyć pokoju: ${(err as Error).message}`;
        }
      },
    },
    h('h2', 'Nowa gra'),
    h('label.field', h('span', 'Imię'), ctx.nameInput),
    h(
      'label.field',
      h('span', 'Misja'),
      h(
        'select',
        {
          name: 'mission',
          onchange: (e: Event) => {
            form.mission = (e.target as HTMLSelectElement).value;
            redraw();
          },
        },
        missions.map((m) => h('option', { value: m.id, selected: m.id === form.mission }, missionName(m))),
      ),
    ),
    mission ? missionCard(mission, 'lobby') : null,
    h(
      'label.field',
      h('span', `Liczba graczy (ta misja: ${playersText(range)})`),
      h(
        'select',
        {
          name: 'seats',
          onchange: (e: Event) => {
            form.seats = Number((e.target as HTMLSelectElement).value);
            drawSeats();
          },
        },
        Array.from({ length: range.max - range.min + 1 }, (_, i) => range.min + i).map((n) =>
          h('option', { value: String(n), selected: n === form.seats }, String(n)),
        ),
      ),
    ),
    h('div.field', h('span', 'Kto gra (zaznacz boty)'), seatList),
    allCards.length
      ? h(
          'div.field',
          h('span', 'Wyposażenie'),
          allCards.map((c) =>
            h(
              'label.equip-opt',
              h('input', {
                type: 'checkbox',
                name: 'equipment',
                value: c.id,
                checked: form.equipment.has(c.id),
                onchange: (e: Event) => {
                  if ((e.target as HTMLInputElement).checked) form.equipment.add(c.id);
                  else form.equipment.delete(c.id);
                },
              }),
              h(
                'span',
                h('b', equipmentName(c)),
                ` · użyć: ${c.uses}`,
                h('br'),
                h('small.hint', equipmentHint(c)),
              ),
            ),
          ),
        )
      : null,
    h('button.primary', { type: 'submit' }, 'Utwórz pokój'),
    error,
  );
}

// ---- Table ----

export interface WireTableCtx {
  state: WireStateMsg;
  ui: WireUi;
  text: TextCtx;
  /** Mission texts, when the game list has been loaded. */
  mission: MissionInfo | null;
  setUi(ui: WireUi): void;
  act(move: WireMove): void;
  playAgain(): void;
  newGame(): void;
}

/** What gets drawn on one wire: look, taps and the way to say it in words. */
interface WireMarks {
  target: boolean;
  own: boolean;
  sel: boolean;
  dim: boolean;
}

function wireButton(slot: SlotModel, marks: WireMarks, standTitle: string, ctx: WireTableCtx): HTMLElement {
  const classes = ['w-wire', slot.state];
  if (slot.wire) classes.push('shown', `k-${slot.wire.kind}`);
  else classes.push('down');
  if (slot.mine) classes.push('mine');
  if (slot.peeked) classes.push('peeked');
  if (marks.target) classes.push('pick');
  if (marks.own) classes.push('pick-own');
  if (marks.sel) classes.push('sel');
  if (marks.dim) classes.push('dim');
  const text = !slot.wire
    ? 'zakryty'
    : `${wireText(slot.wire.key)}${slot.state === 'cut' ? ', przecięty' : slot.state === 'marked' ? ', ze znacznikiem' : slot.peeked ? ', podejrzany' : ''}`;
  const label = `${standTitle}, ${slot.slot + 1}. kabel: ${text}`;
  const attrs: Record<string, unknown> = {
    class: classes.join(' '),
    title: label,
    'aria-label': label,
    'data-stand': slot.stand,
    'data-slot': slot.slot,
    'data-state': slot.state,
  };
  if (slot.wire) attrs['data-wire'] = slot.wire.key;
  const art = h('span.w-art');
  art.innerHTML = wireSvg({ key: slot.wire?.key ?? null, state: slot.state, mine: slot.mine, peeked: slot.peeked });
  const tappable = marks.target || marks.own;
  if (tappable) {
    attrs.type = 'button';
    attrs.onclick = () => ctx.setUi(tapSpot(ctx.ui, ctx.state.legal, { stand: slot.stand, slot: slot.slot }));
  }
  return h(tappable ? 'button' : 'div', attrs, art, h('span.w-no', String(slot.slot + 1)));
}

interface Picks {
  targets: Set<string>;
  owns: Set<string>;
  glowOwn: boolean;
  dim: Set<string>;
  sel: Set<string>;
}

function standView(stand: StandModel, picks: Picks, ctx: WireTableCtx): HTMLElement {
  return h(
    `section.w-stand${stand.mine ? '.mine' : ''}${stand.active ? '.active' : ''}`,
    { 'data-stand': stand.stand, 'data-seat': stand.seat },
    h(
      'div.w-stand-head',
      h('b', stand.title),
      stand.active && !ctx.state.view.outcome ? h('span.badge.turn', 'ma ruch') : null,
      stand.announced && stand.index === 1 ? h('span.badge', 'ujawnił(a) kabel') : null,
      h('span.w-count', `${stand.uncut} do przecięcia`),
    ),
    h(
      'div.w-wires',
      stand.slots.map((s) => {
        const k = spotKey(s);
        return wireButton(
          s,
          {
            target: picks.targets.has(k),
            own: picks.owns.has(k) && picks.glowOwn,
            sel: picks.sel.has(k),
            dim: picks.dim.has(k),
          },
          stand.title,
          ctx,
        );
      }),
    ),
  );
}

function failuresView(v: WireStateMsg['view']): HTMLElement {
  return h(
    'div.w-failures',
    { title: `Porażki: ${v.failures} z ${v.failure_limit}` },
    h('span.stat-label', 'Porażki'),
    h(
      'span.w-pips',
      Array.from({ length: v.failure_limit }, (_, i) => h(`span.w-pip${i < v.failures ? '.on' : ''}`)),
    ),
    h('b.w-fail-count', `${v.failures}/${v.failure_limit}`),
  );
}

function wireChip(key: string): HTMLElement {
  const el = h('span.w-chip', { 'data-wire': key });
  el.innerHTML = wireChipSvg(key);
  return el;
}

/** The token pool: how many info tokens of each value are left. */
function poolView(v: WireView): HTMLElement {
  return h(
    'div.w-pool',
    tokenPool(v).map((p) =>
      h(
        `div.w-pool-item${p.left === 0 ? '.empty' : ''}`,
        { 'data-wire': p.key, 'data-left': p.left, title: `Żetony wartości ${p.value}: zostało ${p.left} z ${p.total}` },
        wireChip(p.key),
        h(
          'span.w-pool-dots',
          Array.from({ length: p.total }, (_, i) => h(`span.w-dot${i < p.left ? '.on' : ''}`)),
        ),
      ),
    ),
  );
}

function marksView(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  if (!v.marking || v.outcome) return null;
  const done = v.marked.filter(Boolean).length;
  return h(
    'section.w-marks',
    h('h3', 'Oznacz jeden swój kabel'),
    h(
      'p.hint',
      `Zanim ruszy gra, każdy gracz po kolei (od kapitana) kładzie żeton na jednym swoim kablu. Oznaczyło ${done} z ${v.marked.length}. Pula żetonów (po 2 na wartość):`,
    ),
    poolView(v),
  );
}

function ownValue(v: WireView, s: Spot): string | null {
  const key = v.stands[s.stand]?.[s.slot]?.wire;
  return key ? wireText(key) : null;
}

/** What the confirm button says for the current picks. */
function confirmLabel(ctx: WireTableCtx, ready: WireMove | null): string {
  const { ui, text, state } = ctx;
  const v = state.view;
  if (!ready) {
    const step = nextStep(ui, state.legal);
    return step === 'own' ? 'Wybierz swój kabel' : 'Wybierz kabel';
  }
  const own = ui.owns.map((o) => `${ownText(text, o)} = ${ownValue(v, o) ?? '?'}`).join(' i ');
  const target = ui.picks.map((p) => spotText(text, p));
  switch (ready.kind) {
    case 'mark':
      return `Potwierdź: oznacz ${own}`;
    case 'announce':
      return `Potwierdź: ujawnij ${own}`;
    case 'guess':
      return `Potwierdź: ${target[0]} – ${own}`;
    case 'double_guess':
      return `Potwierdź: ${target[0]} – ${own}`;
    case 'double_detector':
      return `Potwierdź: ${target.join(' i ')} – ${own}`;
    case 'compare':
    case 'swap_wires':
      return `Potwierdź: ${target.join(' i ')}`;
    default:
      return `Potwierdź: ${target[0] ?? 'użyj'}`;
  }
}

/** Short lines under the hint: what is picked so far. */
function pickSummary(ctx: WireTableCtx): HTMLElement | null {
  const { ui, text, state } = ctx;
  if (!ui.picks.length && !ui.owns.length) return null;
  const parts: string[] = [];
  if (ui.picks.length) parts.push(`Wskazujesz: ${ui.picks.map((p) => spotText(text, p)).join(' i ')}`);
  if (ui.owns.length) {
    parts.push(`Twój wybór: ${ui.owns.map((o) => `${ownText(text, o)} (wartość ${ownValue(state.view, o) ?? '?'})`).join(' i ')}`);
  }
  return h('p.w-picked', parts.join(' · '));
}

function actionPanel(ctx: WireTableCtx): HTMLElement | null {
  const { state, ui, text } = ctx;
  const v = state.view;
  if (v.outcome || v.active !== v.player) {
    if (!v.outcome && v.active !== null) {
      const hint = v.marking ? 'Czekasz, aż pozostali oznaczą swoje kable.' : 'Czekasz na swoją kolej.';
      return h('section.w-action.idle', h('p.hint', `${turnText(v, text)}… ${hint}`));
    }
    return null;
  }
  const legal = state.legal;
  const cancel = h('button', { type: 'button', class: 'w-cancel', onclick: () => ctx.setUi(initialUi()) }, 'Anuluj');
  const ready = readyMove(ui, legal);
  const confirm = h(
    'button.primary.w-confirm',
    { type: 'button', disabled: !ready, onclick: () => ready && ctx.act(ready) },
    confirmLabel(ctx, ready),
  );
  const idle = ui.picks.length === 0 && ui.owns.length === 0;
  const plainGuess = ui.mode.type === 'guess' && !isMarking(legal);
  const parts: (HTMLElement | null)[] = [
    h('p.w-hint', { 'data-step': nextStep(ui, legal) }, stepHint(ui, legal, v.equipment)),
    pickSummary(ctx),
  ];
  if (plainGuess && idle) {
    parts.push(soloCutBar(ctx), detectorBar(ctx), announceBar(ctx));
  } else {
    parts.push(confirm, idle && isMarking(legal) ? null : cancel);
  }
  return h('section.w-action.mine', parts);
}

function soloCutBar(ctx: WireTableCtx): HTMLElement | null {
  const wires = soloCutWires(ctx.state.legal);
  if (!wires.length) return null;
  return h(
    'div.w-solo',
    h('span.stat-label', 'Przetnij samodzielnie (masz wszystkie sztuki):'),
    h(
      'div.w-values',
      wires.map((key) => {
        const el = h('button', {
          type: 'button',
          class: 'w-solo-cut',
          title: `Przetnij wszystkie kable ${wireText(key)}`,
          'data-wire': key,
          onclick: () => ctx.act({ kind: 'solo_cut', wire: key }),
        });
        el.innerHTML = wireChipSvg(key);
        return el;
      }),
    ),
  );
}

function detectorBar(ctx: WireTableCtx): HTMLElement | null {
  if (!detectorReady(ctx.state.legal)) return null;
  return h(
    'button',
    { type: 'button', class: 'w-detector', onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'detector' })) },
    'Użyj podwójnego wykrywacza (pomocnik)',
  );
}

function announceBar(ctx: WireTableCtx): HTMLElement | null {
  if (!announceReady(ctx.state.legal)) return null;
  return h(
    'button',
    { type: 'button', class: 'w-announce', onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'announce' })) },
    'Ujawnij swój kabel',
  );
}

function helpersView(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  if (!v.helpers.length) return null;
  const card = (hp: WireHelper): HTMLElement => {
    const mine = hp.seat === v.player;
    const who = mine ? 'Ty' : ctx.text.isBot(hp.seat) ? `Bot ${hp.seat + 1}` : ctx.text.name(hp.seat);
    return h(
      `div.w-helper${hp.used ? '.used' : ''}${mine ? '.mine' : ''}`,
      { 'data-seat': hp.seat, 'data-helper': hp.id, 'data-used': hp.used ? '1' : '0' },
      h('div.w-helper-top', h('b', hp.name), h('span.badge.uses', hp.used ? 'użyty' : 'gotowy')),
      h('small.hint', `${who} · podwójny wykrywacz`),
      mine ? h('details.w-helper-desc', h('summary', 'Co potrafi?'), h('p.hint', hp.description)) : null,
    );
  };
  return h('section.w-helpers', h('h3', 'Pomocnicy'), h('div.w-helper-list', v.helpers.map(card)));
}

function equipmentView(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  if (!v.equipment.length) return null;
  const usable = v.active === v.player && !v.outcome ? usableEquipment(ctx.state.legal) : new Set<string>();
  return h(
    'section.w-equip',
    h('h3', 'Wyposażenie'),
    h(
      'div.w-eq-list',
      v.equipment.map((eq) => {
        const plan = equipmentPlan(eq.effect);
        const active = ctx.ui.mode.type === 'equip' && ctx.ui.mode.id === eq.id;
        return h(
          `div.w-eq${eq.uses_left === 0 ? '.spent' : ''}${active ? '.active' : ''}`,
          { title: eq.description, 'data-equipment': eq.id },
          h('b', equipmentName(eq)),
          h('span.badge.uses', `${eq.uses_left}/${eq.uses}`),
          h('small.hint', equipmentHint(eq)),
          plan !== 'passive' && usable.has(eq.id)
            ? h(
                'button',
                {
                  type: 'button',
                  class: 'w-use',
                  onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'equip', id: eq.id })),
                },
                active ? 'Anuluj' : 'Użyj',
              )
            : null,
        );
      }),
    ),
  );
}

function logView(ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const lines = [...v.log].reverse();
  return h(
    'section.w-log',
    h('h3', 'Dziennik'),
    lines.length
      ? h(
          'ol.w-log-list',
          lines.map((ev) => h(`li.ev-${ev.type}${'hit' in ev ? (ev.hit ? '.hit' : '.miss') : ''}`, { 'data-n': ev.n }, logText(ev, ctx.text))),
        )
      : h('p.hint', 'Jeszcze nic się nie wydarzyło.'),
  );
}

function endView(ctx: WireTableCtx): HTMLElement | null {
  const outcome = ctx.state.view.outcome;
  if (!outcome) return null;
  const t = outcomeText(outcome);
  return h(
    `section.w-end.${outcome.result}`,
    h('h2', t.title),
    h('p', t.detail),
    h('p.hint', `Porażki: ${ctx.state.view.failures}/${ctx.state.view.failure_limit} · wykonane akcje: ${ctx.state.view.turn}`),
    h('button.primary.w-again', { type: 'button', onclick: ctx.playAgain }, 'Zagraj ponownie'),
    h('button.w-new', { type: 'button', onclick: ctx.newGame }, 'Wróć do wyboru gry'),
  );
}

function rulesView(ctx: WireTableCtx): HTMLElement {
  const notes = ruleNotes(ctx.state.view);
  return h(
    'details.w-rules',
    {
      open: rulesOpen,
      ontoggle: (e: Event) => (rulesOpen = (e.target as HTMLDetailsElement).open),
    },
    h('summary', 'Zasady tej misji'),
    ctx.mission ? missionCard(ctx.mission, 'table') : null,
    h('h4.w-rules-sub', 'W skrócie, przy tym stole'),
    h('ul', [
      h('li', 'Trafione kable przecinają się parami; wygrywacie, gdy przetniecie wszystkie.'),
      ...notes.map((n) => h('li', n)),
    ]),
  );
}

export function renderWireTable(ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const stands = standOrder(buildStands(v, ctx.text.name), v.player, v.announced.length);
  const mineNow = v.active === v.player && !v.outcome;
  const legal = ctx.state.legal;
  const ok = mineNow ? pickable(legal, ctx.ui) : { targets: new Set<string>(), owns: new Set<string>() };
  const picks: Picks = {
    targets: ok.targets,
    owns: ok.owns,
    glowOwn: mineNow && nextStep(ctx.ui, legal) !== 'target',
    dim: mineNow ? dimmedOwn(v, ctx.ui, legal) : new Set<string>(),
    sel: new Set([...ctx.ui.picks, ...ctx.ui.owns].map(spotKey)),
  };
  const missionTitle = ctx.mission ? missionName(ctx.mission) : v.mission;
  const defs = h('div.w-defs');
  defs.innerHTML = wireDefsSvg();
  const pool = Object.keys(v.tokens_left).length && !v.marking ? h('details.w-pool-box', h('summary', 'Pula żetonów'), poolView(v)) : null;

  return h(
    'main.table.wire',
    defs,
    endView(ctx) ??
      h(
        `section.w-status${mineNow ? '.your-turn' : ''}`,
        h(
          'div',
          h('div.phase', `${missionTitle} · akcje: ${v.turn}`),
          h('div.status-text', turnText(v, ctx.text)),
        ),
        failuresView(v),
      ),
    marksView(ctx),
    h('div.w-stands', stands.map((s) => standView(s, picks, ctx))),
    actionPanel(ctx),
    helpersView(ctx),
    equipmentView(ctx),
    pool,
    logView(ctx),
    rulesView(ctx),
  );
}
