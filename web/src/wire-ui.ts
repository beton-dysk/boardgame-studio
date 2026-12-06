// DOM of the wire-coop ("Kable") game: the create-room form and the table.
// All rules and texts live in wire.ts; this file only draws and wires events.

import { h } from './dom';
import { missionDescription, missionName, playersText } from './games';
import type { CreateRoomReq } from './net';
import type { GameInfo, MissionInfo, WireMove, WireStateMsg } from './types';
import {
  buildRows,
  equipmentHint,
  equipmentName,
  equipmentPlan,
  initialUi,
  logText,
  offeredValues,
  parseWire,
  outcomeText,
  pickable,
  posKey,
  readyMove,
  rowOrder,
  ruleNotes,
  setMode,
  slotBounds,
  soloCutWires,
  spotText,
  tapSlot,
  toggleValue,
  turnText,
  usableEquipment,
  valueOptions,
  wireText,
  type RowModel,
  type SlotModel,
  type TextCtx,
  type WireFace,
  type WireUi,
} from './wire';

export { initialUi };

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
  return game.options.missions ?? [];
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
        missions.map((m) =>
          h('option', { value: m.id, selected: m.id === form.mission }, `${missionName(m)} (${playersText(m.players)} graczy)`),
        ),
      ),
    ),
    mission ? h('p.hint.mission-desc', missionDescription(mission)) : null,
    h(
      'label.field',
      h('span', 'Liczba graczy'),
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

function tileFace(w: WireFace): HTMLElement {
  return h('span.w-face', w.label, w.sub ? h('small', w.sub) : null);
}

function tile(slot: SlotModel, pick: boolean, selected: boolean, ctx: WireTableCtx): HTMLElement {
  const classes = ['w-tile', slot.state];
  if (slot.wire) classes.push('shown', `k-${slot.wire.kind}`);
  else classes.push('down');
  if (slot.peeked) classes.push('peeked');
  if (pick) classes.push('pick');
  if (selected) classes.push('sel');
  const text = !slot.wire
    ? 'zakryty'
    : `${wireText(slot.wire.key)}${slot.state === 'cut' ? ', przecięty' : slot.state === 'marked' ? ', ze znacznikiem' : slot.peeked ? ', podejrzany' : ''}`;
  const label = `${slot.slot + 1}. kabel: ${text}`;
  const attrs: Record<string, unknown> = {
    class: classes.join(' '),
    title: label,
    'aria-label': label,
    'data-seat': slot.seat,
    'data-slot': slot.slot,
    'data-state': slot.state,
  };
  if (slot.wire) attrs['data-wire'] = slot.wire.key;
  let el: HTMLElement;
  if (pick) {
    attrs.type = 'button';
    attrs.onclick = () =>
      ctx.setUi(tapSlot(ctx.ui, ctx.state.legal, ctx.state.view.equipment, { seat: slot.seat, slot: slot.slot }, ctx.state.view.player));
    el = h('button', attrs, slot.wire ? tileFace(slot.wire) : h('span.w-face', ''));
  } else {
    el = h('div', attrs, slot.wire ? tileFace(slot.wire) : h('span.w-face', ''));
  }
  // Numbers get a hue from their value; the colour is only decoration.
  if (slot.wire?.value != null) el.style.setProperty('--hue', String((slot.wire.value * 29) % 360));
  return el;
}

function rowView(row: RowModel, picks: Set<string>, ctx: WireTableCtx): HTMLElement {
  const sel = new Set(ctx.ui.picks.map((p) => posKey(p.seat, p.slot)));
  return h(
    `section.w-row${row.mine ? '.mine' : ''}${row.active ? '.active' : ''}`,
    { 'data-seat': row.seat },
    h(
      'div.w-row-head',
      h('b', row.mine ? `Twoje kable (${row.name})` : row.name),
      row.active && !ctx.state.view.outcome ? h('span.badge.turn', 'ma ruch') : null,
      row.announced ? h('span.badge', 'ujawnił(a) kabel') : null,
      h('span.w-count', `${row.uncut} do przecięcia`),
    ),
    h(
      'div.w-tiles',
      row.slots.map((s) => {
        const k = posKey(s.seat, s.slot);
        return tile(s, picks.has(k), sel.has(k), ctx);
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

function valueButton(w: WireFace, plausible: boolean, selected: boolean, onclick: () => void): HTMLElement {
  const el = h(
    'button',
    {
      type: 'button',
      class: `w-val w-tile shown k-${w.kind}${plausible ? '' : ' dim'}${selected ? ' sel' : ''}`,
      title: `${wireText(w.key)}${plausible ? '' : ' (raczej nie pasuje do tego miejsca w rzędzie)'}`,
      'data-wire': w.key,
      'data-plausible': plausible ? '1' : '0',
      onclick,
    },
    tileFace(w),
  );
  if (w.value != null) el.style.setProperty('--hue', String((w.value * 29) % 360));
  return el;
}

function actionPanel(ctx: WireTableCtx): HTMLElement | null {
  const { state, ui, text } = ctx;
  const v = state.view;
  if (v.outcome || v.active !== v.player) {
    if (!v.outcome && v.active !== null) {
      return h('section.w-action.idle', h('p.hint', `${turnText(v, text)}… Czekasz na swoją kolej.`));
    }
    return null;
  }
  const legal = state.legal;
  const cancel = h('button', { type: 'button', class: 'w-cancel', onclick: () => ctx.setUi(initialUi()) }, 'Anuluj');
  const ready = readyMove(ui, legal, v.equipment);
  const confirm = (label: string): HTMLElement =>
    h(
      'button.primary.w-confirm',
      { type: 'button', disabled: !ready, onclick: () => ready && ctx.act(ready) },
      label,
    );

  const target = ui.picks[0];
  const spots = ui.picks.map((p) => spotText(text, p));
  const parts: (HTMLElement | null)[] = [];

  if (ui.mode.type === 'guess') {
    if (!target) {
      parts.push(
        h('p.w-hint', 'Twój ruch: dotknij zakrytego kabla innego gracza, aby go wskazać.'),
        soloCutBar(ctx),
        announceBar(ctx),
      );
    } else {
      const bounds = slotBounds(v.rows[target.seat], target.slot);
      const options = valueOptions(offeredValues(ui, legal), bounds);
      parts.push(
        h('p.w-hint', `Wskazujesz ${spots[0]}. Jaką wartość nazywasz?`),
        h(
          'div.w-values',
          options.map((o) =>
            valueButton(o.wire, o.plausible, ui.values.includes(o.wire.key), () => ctx.setUi(toggleValue(ui, o.wire.key))),
          ),
        ),
        confirm(ui.values[0] ? `Potwierdź: ${spots[0]} to ${wireText(ui.values[0])}` : 'Wybierz wartość'),
        cancel,
      );
    }
  } else if (ui.mode.type === 'announce') {
    parts.push(
      h('p.w-hint', 'Dotknij swojego kabla, który chcesz ujawnić wszystkim.'),
      confirm(target ? `Potwierdź: ujawnij swój ${target.slot + 1}. kabel` : 'Wybierz swój kabel'),
      cancel,
    );
  } else {
    const id = ui.mode.id;
    const eq = v.equipment.find((e) => e.id === id);
    const plan = eq ? equipmentPlan(eq.effect) : 'passive';
    const name = eq ? equipmentName(eq) : id;
    if (plan === 'target') {
      parts.push(
        h('p.w-hint', `Karta „${name}”: dotknij zakrytego kabla innego gracza.`),
        confirm(target ? `Potwierdź: użyj na ${spots[0]}` : 'Wybierz kabel'),
        cancel,
      );
    } else if (plan === 'pair') {
      parts.push(
        h('p.w-hint', `Karta „${name}”: dotknij dwóch zakrytych kabli${ui.picks.length === 1 ? ` (pierwszy: ${spots[0]})` : ''}.`),
        confirm(ready ? `Potwierdź: ${spots[0]} i ${spots[1]}` : 'Wybierz dwa kable'),
        cancel,
      );
    } else if (plan === 'double') {
      if (!target) {
        parts.push(h('p.w-hint', `Karta „${name}”: dotknij zakrytego kabla innego gracza.`), cancel);
      } else {
        const bounds = slotBounds(v.rows[target.seat], target.slot);
        const options = valueOptions(offeredValues(ui, legal), bounds);
        parts.push(
          h('p.w-hint', `Karta „${name}”: wskazujesz ${spots[0]}. Nazwij dwie wartości.`),
          h(
            'div.w-values',
            options.map((o) =>
              valueButton(o.wire, o.plausible, ui.values.includes(o.wire.key), () => ctx.setUi(toggleValue(ui, o.wire.key))),
            ),
          ),
          confirm(ready ? `Potwierdź: ${ui.values.map(wireText).join(' lub ')}` : 'Wybierz dwie wartości'),
          cancel,
        );
      }
    }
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
        const w = parseWire(key);
        const el = h(
          'button',
          {
            type: 'button',
            class: `w-solo-cut w-tile shown k-${w.kind}`,
            title: `Przetnij wszystkie kable ${wireText(key)}`,
            'data-wire': key,
            onclick: () => ctx.act({ kind: 'solo_cut', wire: key }),
          },
          tileFace(w),
        );
        if (w.value != null) el.style.setProperty('--hue', String((w.value * 29) % 360));
        return el;
      }),
    ),
  );
}

function announceBar(ctx: WireTableCtx): HTMLElement | null {
  if (!ctx.state.legal.some((m) => m.kind === 'announce')) return null;
  return h(
    'button',
    { type: 'button', class: 'w-announce', onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'announce' })) },
    'Ujawnij swój kabel',
  );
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

export function renderWireTable(ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const rows = buildRows(v, ctx.text.name);
  const picks = v.active === v.player && !v.outcome ? pickable(ctx.state.legal, ctx.ui, v.equipment, v.player) : new Set<string>();
  const mine = v.active === v.player && !v.outcome;
  const notes = ruleNotes(v);
  const missionTitle = ctx.mission ? missionName(ctx.mission) : v.mission;

  return h(
    'main.table.wire',
    endView(ctx) ??
      h(
        `section.w-status${mine ? '.your-turn' : ''}`,
        h(
          'div',
          h('div.phase', `Misja: ${missionTitle} · akcje: ${v.turn}`),
          h('div.status-text', turnText(v, ctx.text)),
        ),
        failuresView(v),
      ),
    equipmentView(ctx),
    h('div.w-rows', rowOrder(rows, v.player).map((r) => rowView(r, picks, ctx))),
    actionPanel(ctx),
    logView(ctx),
    h(
      'details.w-rules',
      h('summary', 'Zasady tej misji'),
      ctx.mission ? h('p.hint', missionDescription(ctx.mission)) : null,
      h('ul', [
        h('li', 'Trafione kable przecinają się parami; wygrywacie, gdy przetniecie wszystkie.'),
        ...notes.map((n) => h('li', n)),
      ]),
    ),
  );
}
