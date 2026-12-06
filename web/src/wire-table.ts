// The wire-coop table seen from above: a felt surface with every stand at the
// seat of its owner (mine at the bottom, large; the others smaller, turned to
// face the centre), the token pool, the failure counter and the equipment in
// the middle, and a helper card at every seat. Every wire, token, seat and card
// has a stable element id (wire-anim.ts) so moves can be animated.
// The action bar and the log are drawn by wire-ui.ts, outside the table.

import { h } from './dom';
import type { WireHelper, WireView } from './types';
import {
  buildStands,
  equipmentHint,
  equipmentName,
  equipmentPlan,
  orientOf,
  setMode,
  spotKey,
  tableZones,
  tapSpot,
  tokenPool,
  usableEquipment,
  wireText,
  type Place,
  type SlotModel,
  type StandModel,
} from './wire';
import {
  FAILURES_ID,
  POOL_ID,
  equipmentId,
  helperId,
  poolItemId,
  poolTokenId,
  seatId,
  standId,
  wireId,
} from './wire-anim';
import { wireChipSvg, wireSvg, type Orient } from './wire-svg';
import type { WireTableCtx } from './wire-ui';

/** What gets drawn on one wire: look, taps and the way to say it in words. */
interface WireMarks {
  target: boolean;
  own: boolean;
  sel: boolean;
  dim: boolean;
}

export interface Picks {
  targets: Set<string>;
  owns: Set<string>;
  glowOwn: boolean;
  dim: Set<string>;
  sel: Set<string>;
}

// The zoomed stand survives redraws (the table redraws on every state).
let zoomed: number | null = null;
let zoomRoom = '';

function wireButton(
  slot: SlotModel,
  marks: WireMarks,
  standTitle: string,
  orient: Orient,
  idPrefix: string,
  ctx: WireTableCtx,
): HTMLElement {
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
    id: idPrefix ? `${idPrefix}-${wireId(slot.stand, slot.slot)}` : wireId(slot.stand, slot.slot),
    class: classes.join(' '),
    title: label,
    'aria-label': label,
    'data-stand': slot.stand,
    'data-slot': slot.slot,
    'data-state': slot.state,
  };
  if (slot.wire) attrs['data-wire'] = slot.wire.key;
  const art = h('span.w-art');
  art.innerHTML = wireSvg({ key: slot.wire?.key ?? null, state: slot.state, mine: slot.mine, peeked: slot.peeked }, orient);
  const tappable = marks.target || marks.own;
  if (tappable) {
    attrs.type = 'button';
    attrs.onclick = () => ctx.setUi(tapSpot(ctx.ui, ctx.state.legal, { stand: slot.stand, slot: slot.slot }));
  }
  return h(tappable ? 'button' : 'div', attrs, art, h('span.w-no', String(slot.slot + 1)));
}

/** A small card-shaped icon for a helper chip. */
function helperIcon(): HTMLElement {
  const el = h('span.w-helper-ico');
  el.innerHTML =
    '<svg viewBox="0 0 24 32" aria-hidden="true" focusable="false"><rect x="1.5" y="1.5" width="21" height="29" rx="4" fill="#f1ead8" stroke="#8a5a21" stroke-width="2"/>' +
    '<path d="M12 7 v6 M8 13 h8 v4 a4 4 0 0 1 -8 0 z M12 21 v5" fill="none" stroke="#2b2418" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';
  return el;
}

/** A seat's helper: a full card for me, a small chip for the others. */
function helperCard(hp: WireHelper, ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const mine = hp.seat === v.player;
  const who = mine ? 'Ty' : ctx.text.isBot(hp.seat) ? `Bot ${hp.seat + 1}` : ctx.text.name(hp.seat);
  const attrs = {
    id: helperId(hp.seat),
    title: `${who}: ${hp.name} (${hp.used ? 'użyty' : 'gotowy'}) – ${hp.description}`,
    'data-seat': hp.seat,
    'data-helper': hp.id,
    'data-used': hp.used ? '1' : '0',
  };
  const cls = `div.w-helper${hp.used ? '.used' : ''}${mine ? '.mine' : ''}`;
  if (!mine) {
    return h(cls, attrs, helperIcon(), h('span.w-helper-name', hp.name), h('span.badge.uses', hp.used ? 'użyty' : 'gotowy'));
  }
  return h(
    cls,
    attrs,
    h('div.w-helper-top', helperIcon(), h('b', hp.name), h('span.badge.uses', hp.used ? 'użyty' : 'gotowy')),
    h('small.hint', `${who} · podwójny wykrywacz`),
    h('details.w-helper-desc', h('summary', 'Co potrafi?'), h('p.hint', hp.description)),
  );
}

function standTray(
  stand: StandModel,
  place: Place,
  picks: Picks,
  ctx: WireTableCtx,
  opts: { idPrefix?: string; zoomPanel?: boolean } = {},
): HTMLElement {
  const v = ctx.state.view;
  const prefix = opts.idPrefix ?? '';
  const orient = opts.zoomPanel ? 'up' : orientOf(place);
  const helper = v.helpers.find((hp) => hp.seat === stand.seat);
  const showHelper = !stand.mine && stand.index === 1 && helper && !opts.zoomPanel;
  const head = h(
    `div.w-stand-head${stand.mine || opts.zoomPanel ? '' : '.zoomable'}`,
    stand.mine || opts.zoomPanel
      ? {}
      : {
          role: 'button',
          tabindex: 0,
          title: 'Dotknij, aby powiększyć ten stojak',
          onclick: () => {
            zoomed = zoomed === stand.stand ? null : stand.stand;
            ctx.setUi(ctx.ui);
          },
        },
    h('b', stand.title),
    stand.active && !v.outcome ? h('span.badge.turn', 'ma ruch') : null,
    stand.announced && stand.index === 1 ? h('span.badge', 'ujawnił(a) kabel') : null,
    h('span.w-count', `${stand.uncut} do przecięcia`),
  );
  return h(
    `section.w-stand.o-${orient}${stand.mine ? '.mine' : ''}${stand.active ? '.active' : ''}`,
    { id: prefix ? `${prefix}-${standId(stand.stand)}` : standId(stand.stand), 'data-stand': stand.stand, 'data-seat': stand.seat },
    head,
    showHelper ? helperCard(helper, ctx) : null,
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
          orient,
          prefix,
          ctx,
        );
      }),
    ),
  );
}

function failuresView(v: WireView): HTMLElement {
  return h(
    'div.w-failures',
    { id: FAILURES_ID, title: `Porażki: ${v.failures} z ${v.failure_limit}`, 'data-failures': v.failures },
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

/** The token pool: how many info tokens of each value are left; an empty value is struck out. */
function poolView(v: WireView): HTMLElement {
  return h(
    'div.w-pool',
    { id: POOL_ID },
    tokenPool(v).map((p) =>
      h(
        `div.w-pool-item${p.left === 0 ? '.empty' : ''}`,
        {
          id: poolItemId(p.key),
          'data-wire': p.key,
          'data-left': p.left,
          title: p.left === 0 ? `Wartość ${p.value}: żetonów brak` : `Żetony wartości ${p.value}: zostało ${p.left} z ${p.total}`,
        },
        wireChip(p.key),
        h(
          'span.w-pool-dots',
          Array.from({ length: p.total }, (_, i) => h(`span.w-dot${i < p.left ? '.on' : ''}`, { id: poolTokenId(p.key, i) })),
        ),
        p.left === 0 ? h('span.w-pool-none', 'brak') : null,
      ),
    ),
  );
}

function equipmentCards(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  if (!v.equipment.length) return null;
  const usable = v.active === v.player && !v.outcome ? usableEquipment(ctx.state.legal) : new Set<string>();
  return h(
    'div.w-equip',
    h('span.stat-label', 'Wyposażenie'),
    v.equipment.map((eq) => {
      const plan = equipmentPlan(eq.effect);
      const active = ctx.ui.mode.type === 'equip' && ctx.ui.mode.id === eq.id;
      return h(
        `div.w-eq${eq.uses_left === 0 ? '.spent' : ''}${active ? '.active' : ''}`,
        { id: equipmentId(eq.id), title: eq.description, 'data-equipment': eq.id },
        h('b', equipmentName(eq)),
        h('span.badge.uses', `${eq.uses_left}/${eq.uses}`),
        h('small.hint', equipmentHint(eq)),
        plan !== 'passive' && usable.has(eq.id)
          ? h(
              'button',
              { type: 'button', class: 'w-use', onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'equip', id: eq.id })) },
              active ? 'Anuluj' : 'Użyj',
            )
          : null,
      );
    }),
  );
}

/** The middle of the table: failures, the token pool and the equipment. */
function centre(ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const hasPool = Object.keys(v.tokens_left).length > 0;
  return h(
    `div.w-centre${v.marking && !v.outcome ? '.marking' : ''}`,
    failuresView(v),
    hasPool ? h('div.w-pool-box', h('span.stat-label', 'Pula żetonów (po 2 na wartość)'), poolView(v)) : null,
    equipmentCards(ctx),
  );
}

/**
 * The table and, when a stand is zoomed, a large copy of that stand below it.
 * `picks` says which wires glow and which are selected.
 */
export function tableView(ctx: WireTableCtx, picks: Picks): HTMLElement[] {
  const v = ctx.state.view;
  if (zoomRoom !== ctx.room) {
    zoomRoom = ctx.room;
    zoomed = null;
  }
  const seats = v.announced.length;
  const stands = buildStands(v, ctx.text.name);
  const zones = tableZones(stands, seats, v.player);
  const zone = (place: Place): HTMLElement | null => {
    const list = zones[place];
    if (!list.length) return null;
    const seatIds = [...new Set(list.map((s) => s.seat))];
    const mine = seatIds.includes(v.player);
    const active = !v.outcome && list.some((s) => s.active);
    const body: (HTMLElement | null)[] = list.map((s) => standTray(s, place, picks, ctx));
    // My own helper card sits in front of my stands.
    if (mine) {
      const hp = v.helpers.find((x) => x.seat === v.player);
      if (hp) body.push(helperCard(hp, ctx));
    }
    return h(
      `div.w-zone.z-${place}${mine ? '.mine' : ''}${active ? '.active' : ''}`,
      { id: seatIds.length === 1 ? seatId(seatIds[0]) : `seats-${place}`, 'data-place': place, 'data-seats': seatIds.join(' ') },
      body,
    );
  };
  const sides = zones.left.length > 0 || zones.right.length > 0;
  const table = h(
    `div.w-table${sides ? '.has-sides' : ''}`,
    { id: 'w-table' },
    zone('top'),
    zone('left'),
    centre(ctx),
    zone('right'),
    zone('bottom'),
  );
  const out: HTMLElement[] = [table];
  const big = zoomed === null ? undefined : stands.find((s) => s.stand === zoomed);
  if (big) {
    out.push(
      h(
        'section.w-zoom',
        h('div.w-zoom-head', h('b', 'Powiększenie'), h('button', { type: 'button', onclick: () => ((zoomed = null), ctx.setUi(ctx.ui)) }, 'Zamknij')),
        standTray(big, 'bottom', picks, ctx, { idPrefix: 'z', zoomPanel: true }),
      ),
    );
  } else {
    zoomed = null;
  }
  return out;
}
