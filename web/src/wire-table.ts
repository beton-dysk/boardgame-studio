// The wire-coop table: I sit at the bottom with my stand(s), the other players'
// stands sit on an arc at the top (together at most 60 degrees, each turned a
// little towards me), the cut-progress track and the failure fuse are in the
// middle, the shared cards (mission, equipment) lie at the left edge, my helper
// card at my seat, and the info-token pool is a collapsed tab at the right
// edge, and the helper drawer is a second tab above the progress track. Every wire has a mark slot in front of it (below it on my stand, above
// it on the stands across). Every wire, token, seat and card has a stable
// element id (wire-anim.ts) so moves can be animated.
// The confirm pill and the tray buttons are in wire-act.ts; the log and the rules
// are drawn by wire-ui.ts.

import { h } from './dom';
import { publishedWireFace } from './cardforge';
import type { MissionInfo, WireEquipment, WireHelper, WireView } from './types';
import {
  buildStands,
  equipmentHint,
  equipmentName,
  equipmentPlan,
  parseWire,
  setMode,
  spotKey,
  tapSpot,
  helperUsable,
  tokenPool,
  usableEquipment,
  wireText,
  type SlotModel,
  type StandModel,
} from './wire';
import { actionBar, trayActions } from './wire-act';
import { arcOrder, arcPositions, arcSwing, myStands } from './wire-arc';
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
import {
  equipmentCardModel,
  equipmentCardSvg,
  helperCardModel,
  helperCardSvg,
  infoTokenSvg,
  missionCardModel,
  missionCardSvg,
} from './wire-cards';
import { cutPieceSvg, wireChipSvg, wireSvg, type Orient } from './wire-svg';
import { buildTrack, fuseSvg, trackSvg } from './wire-track';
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

/** A card that is shown enlarged. */
export type CardRef = { kind: 'mission' } | { kind: 'helper'; seat: number } | { kind: 'equipment'; id: string };

/**
 * Parts of the screen that survive redraws (the table redraws on every state):
 * the zoomed stand, the open pool tab and side panel, the enlarged card.
 */
export const tbl = {
  zoomed: null as number | null,
  room: '',
  poolOpen: false,
  /** The helper drawer is slid out. */
  helpersOpen: false,
  side: null as 'log' | 'rules' | null,
  card: null as CardRef | null,
  /** The mission card lies on its back (rules). */
  missionBack: false,
};

const svgSpan = (cls: string, svg: string): HTMLElement => {
  const el = h(`span.${cls}`);
  el.innerHTML = svg;
  return el;
};

// ---- Wires, mark slots and stands ----

/**
 * The mark slot in front of a wire. It only shows something when a token lies in
 * it (an empty slot keeps its room, so the cut wires of one stand stay in a line,
 * but draws nothing: new players do not have to guess what it is for).
 */
function markSlot(slot: SlotModel, ctx: WireTableCtx): HTMLElement {
  const m = slot.mark;
  const el = h(
    `div.w-mark${m ? '.has' : '.empty'}${m?.fuzzy ? '.fuzzy' : ''}${m?.differs ? '.differs' : ''}${slot.state === 'cut' ? '.after-cut' : ''}`,
    {
      id: `mark-${slot.stand}-${slot.slot}`,
      'data-stand': slot.stand,
      'data-slot': slot.slot,
      'data-mark': m ? (m.value ?? m.key) : undefined,
      title: m ? `Żeton: ${wireText(m.key)}${m.fuzzy ? ' (±1)' : ''}${m.differs ? ' – inny niż Twój kabel' : ''}` : undefined,
      'aria-hidden': m ? undefined : 'true',
    },
  );
  const deck = ctx.cardForgeDecks?.markers;
  if (m?.value !== null && m && deck) {
    const face = publishedWireFace(deck, `mark-${m.value}`, false, 'wire-marker', () =>
      svgSpan('w-token-fallback', infoTokenSvg({ value: m.value, exact: !m.fuzzy })),
    );
    if (m.fuzzy) face.classList.add('fuzzy-marker');
    el.replaceChildren(face);
  } else if (m) {
    el.innerHTML = infoTokenSvg({ value: m.value, exact: !m.fuzzy, glyph: m.value === null ? parseWire(m.key).label : undefined });
  }
  return el;
}

/**
 * A cut wire lies in front of the tray (public: everybody sees it), aligned with
 * the pocket it came from. The lane is empty (and invisible) for an uncut wire.
 */
function cutLane(slot: SlotModel, idPrefix: string): HTMLElement {
  const cut = slot.state === 'cut' && slot.wire !== null;
  const el = h(`div.w-cut${cut ? '.has' : '.empty'}`, {
    id: idPrefix ? `${idPrefix}-cut-${slot.stand}-${slot.slot}` : `cut-${slot.stand}-${slot.slot}`,
    'data-stand': slot.stand,
    'data-slot': slot.slot,
    'data-cut': cut ? slot.wire!.key : undefined,
    title: cut ? `Przecięty kabel: ${wireText(slot.wire!.key)}` : undefined,
    'aria-hidden': cut ? undefined : 'true',
  });
  if (cut) el.innerHTML = cutPieceSvg(slot.wire!.key);
  return el;
}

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
  const fallback = () => svgSpan('w-svg', wireSvg({ key: slot.wire?.key ?? null, state: slot.state, mine: slot.mine, peeked: slot.peeked, inSlot: true, stub: true }, orient));
  const deckKey = slot.wire?.kind === 'hazard' ? 'hazard-wires'
    : slot.wire?.kind === 'neutral' ? 'neutral-wires'
      : slot.wire?.kind === 'number' ? 'wires' : undefined;
  const deck = deckKey ? ctx.cardForgeDecks?.[deckKey] : undefined;
  const cableId = slot.wire?.kind === 'number' && slot.wire.value !== null
    ? `wire-${slot.wire.value}`
    : slot.wire
      ? `${slot.wire.kind}-${String(slot.wire.pos).replace('.', '-')}`
      : '';
  if (slot.wire && slot.state !== 'cut' && deck) {
    art.append(publishedWireFace(deck, cableId, false, 'wire-tile', fallback));
  } else {
    art.append(fallback());
  }
  const tappable = marks.target || marks.own;
  if (tappable) {
    attrs.type = 'button';
    attrs.onclick = () => ctx.setUi(tapSpot(ctx.ui, ctx.state.legal, { stand: slot.stand, slot: slot.slot }));
  }
  return h(tappable ? 'button' : 'div', attrs, art);
}

/** The mini helper card in the head of another seat's stand. */
function miniHelper(hp: WireHelper, ctx: WireTableCtx): HTMLElement {
  const who = ctx.text.isBot(hp.seat) ? `Bot ${hp.seat + 1}` : ctx.text.name(hp.seat);
  return h(
    `span.w-helper.mini${hp.used ? '.used' : ''}`,
    {
      id: helperId(hp.seat),
      title: `${who}: ${hp.name} (${hp.used ? 'użyty' : 'gotowy'})`,
      'data-seat': hp.seat,
      'data-helper': hp.id,
      'data-used': hp.used ? '1' : '0',
      role: 'button',
      tabindex: 0,
      // The card sits in the head of a stand that zooms on a tap: this tap enlarges the card only.
      onclick: (e: Event) => {
        e.stopPropagation();
        openCard({ kind: 'helper', seat: hp.seat }, ctx);
      },
    },
    flip(helperCardSvg(helperCardModel(hp), 'front'), helperCardSvg(helperCardModel(hp), 'back'), hp.used),
  );
}

/** The helper card of a seat in the zoomed stand: big, with its name, whether it is used and what it does. */
function zoomedHelper(hp: WireHelper, ctx: WireTableCtx): HTMLElement {
  const who = ctx.text.isBot(hp.seat) ? `Bot ${hp.seat + 1}` : ctx.text.name(hp.seat);
  return h(
    `figure.w-zoom-helper${hp.used ? '.used' : ''}`,
    {
      id: `z-${helperId(hp.seat)}`,
      'data-seat': hp.seat,
      'data-helper': hp.id,
      'data-used': hp.used ? '1' : '0',
      title: `${who}: ${hp.name} (${hp.used ? 'użyty' : 'gotowy'}) – ${hp.description}`,
    },
    h('div.w-card', { onclick: () => openCard({ kind: 'helper', seat: hp.seat }, ctx) }, helperFlip(hp, ctx, 'helper-stand')),
    h(
      'figcaption',
      h('b', hp.name),
      h(`span.w-used-badge${hp.used ? '.used' : '.ready'}`, hp.used ? 'użyty' : 'gotowy'),
    ),
  );
}

function standTray(
  stand: StandModel,
  arc: boolean,
  picks: Picks,
  ctx: WireTableCtx,
  opts: { idPrefix?: string; zoomPanel?: boolean } = {},
): HTMLElement {
  const v = ctx.state.view;
  const prefix = opts.idPrefix ?? '';
  // Seen from my seat the stands across show their other side: terminals towards me.
  const orient: Orient = opts.zoomPanel || !arc ? 'up' : 'down';
  const helper = v.helpers.find((hp) => hp.seat === stand.seat);
  const showHelper = !stand.mine && stand.index === 1 && helper && !opts.zoomPanel;
  const zoomable = !stand.mine && !opts.zoomPanel;
  const head = h(
    `div.w-stand-head${zoomable ? '.zoomable' : ''}`,
    zoomable
      ? {
          role: 'button',
          tabindex: 0,
          title: 'Dotknij, aby powiększyć ten stojak',
          onclick: () => {
            tbl.zoomed = tbl.zoomed === stand.stand ? null : stand.stand;
            ctx.setUi(ctx.ui);
          },
        }
      : {},
    h('b', stand.title),
    stand.active && !v.outcome ? h('span.badge.turn', 'ruch') : null,
    stand.announced && stand.index === 1 ? h('span.badge.ann', 'ujawnił(a)') : null,
    stand.mine && !opts.zoomPanel && !ctx.spectator
      ? h(
          'span.w-legend',
          h('i.lg.priv', { title: 'Wartości kabli w tacy widzisz tylko Ty' }, 'tylko Ty'),
          h('i.lg.pub', { title: 'Przecięte kable przed tacą i żetony widzą wszyscy' }, 'widzą wszyscy'),
        )
      : null,
    stand.mine && !opts.zoomPanel && stand.index === 1 ? trayActions(ctx) : null,
    h('span.w-count', { title: 'Kable do przecięcia' }, `${stand.uncut}`),
    showHelper ? miniHelper(helper, ctx) : null,
  );
  const cells = stand.slots.map((s) => {
    const k = spotKey(s);
    const wire = wireButton(
      s,
      { target: picks.targets.has(k), own: picks.owns.has(k) && picks.glowOwn, sel: picks.sel.has(k), dim: picks.dim.has(k) },
      stand.title,
      orient,
      prefix,
      ctx,
    );
    const slot = markSlot(s, ctx);
    if (prefix) slot.id = `${prefix}-${slot.id}`;
    const cut = cutLane(s, prefix);
    // In front of the tray lie the cut wire and then the mark slot: below the tray
    // on my stand, on the owner's side (above the tray) across the table.
    return h(`div.w-cell${s.slot === 0 ? '.first' : ''}`, orient === 'up' ? [wire, cut, slot] : [slot, cut, wire]);
  });
  return h(
    `section.w-stand.o-${orient}${stand.mine ? '.mine' : ''}${stand.active ? '.active' : ''}`,
    { id: prefix ? `${prefix}-${standId(stand.stand)}` : standId(stand.stand), 'data-stand': stand.stand, 'data-seat': stand.seat },
    head,
    h('div.w-wires', cells),
  );
}

// ---- Cards ----

/** Whose helper card it is, for captions: "Ty", the name of a player or "Bot 2". */
function helperOwner(hp: WireHelper, ctx: WireTableCtx): string {
  if (hp.seat === ctx.state.view.player && !ctx.spectator) return 'Ty';
  return ctx.text.isBot(hp.seat) ? `Bot ${hp.seat + 1}` : ctx.text.name(hp.seat);
}

function openCard(card: CardRef | null, ctx: WireTableCtx): void {
  tbl.card = card;
  ctx.setUi(ctx.ui);
}

/** A two-sided card: both sides are in the DOM, CSS turns it (transition on `.flipped`, keyframes on `anim-flip`). */
function flip(frontSvg: string, backSvg: string, flipped: boolean): HTMLElement {
  return h(`span.w-flip${flipped ? '.flipped' : ''}`, svgSpan('w-face.front', frontSvg), svgSpan('w-face.back', backSvg));
}

function missionFlip(mission: MissionInfo, flipped: boolean, large = false): HTMLElement {
  const model = missionCardModel(mission);
  const deck = mission.card_forge_deck;
  if (!deck) return flip(missionCardSvg(model, 'front'), missionCardSvg(model, 'back'), flipped);
  const face = (side: 'front' | 'back') => h(`div.w-face.${side}`,
    publishedWireFace(deck, mission.id, side === 'back', large ? 'mission-art mission-art-large' : 'mission-art', () => svgSpan('mission-fallback', missionCardSvg(model, side))),
  );
  return h(`span.w-flip${flipped ? '.flipped' : ''}`, face('front'), face('back'));
}

function missionEdge(ctx: WireTableCtx): HTMLElement | null {
  const m = ctx.mission;
  if (!m) return null;
  return h(
    'div.w-card.w-mission',
    {
      id: 'w-mission',
      'data-mission': m.id,
      'data-side': tbl.missionBack ? 'back' : 'front',
      role: 'button',
      tabindex: 0,
      title: `Misja ${m.number}: ${m.title}`,
      onclick: () => openCard({ kind: 'mission' }, ctx),
    },
    missionFlip(m, tbl.missionBack),
  );
}

function helperFlip(helper: WireHelper, ctx: WireTableCtx, scope: string): HTMLElement {
  const model = helperCardModel(helper);
  const deck = ctx.componentDeck?.('helpers', helper.id);
  if (!deck) return flip(helperCardSvg(model, 'front'), helperCardSvg(model, 'back'), helper.used);
  const face = (side: 'front' | 'back') => h(`span.w-face.${side}`,
    publishedWireFace(deck, helper.id, side === 'back', scope, () => svgSpan('helper-fallback', helperCardSvg(model, side))),
  );
  return h(`span.w-flip${helper.used ? '.flipped' : ''}`, face('front'), face('back'));
}

function equipmentCard(eq: WireEquipment, ctx: WireTableCtx, usable: Set<string>, big = false): HTMLElement {
  const model = equipmentCardModel(eq, equipmentName(eq), equipmentHint(eq));
  const plan = equipmentPlan(eq.effect);
  const active = ctx.ui.mode.type === 'equip' && ctx.ui.mode.id === eq.id;
  const canUse = plan !== 'passive' && usable.has(eq.id);
  const deck = ctx.componentDeck?.('equipment', eq.id);
  return h(
    `div.w-eq${model.locked ? '.locked' : '.unlocked'}${eq.uses_left === 0 ? '.spent' : ''}${active ? '.active' : ''}${big ? '.big' : ''}`,
    {
      id: big ? `big-${equipmentId(eq.id)}` : equipmentId(eq.id),
      title: eq.description,
      'data-equipment': eq.id,
      'data-locked': model.locked ? '1' : '0',
      'data-uses-left': eq.uses_left,
    },
    h(
      'div.w-card',
      big
        ? {}
        : { role: 'button', tabindex: 0, onclick: () => openCard({ kind: 'equipment', id: eq.id }, ctx) },
      deck
        ? publishedWireFace(deck, eq.id, false, big ? 'equipment-art-large' : 'equipment-art', () => svgSpan('w-face', equipmentCardSvg(model)))
        : svgSpan('w-face', equipmentCardSvg(model)),
    ),
    deck ? h('span.w-eq-state', model.locked ? 'Zablokowany' : `Użycia: ${eq.uses_left}`) : null,
    canUse
      ? h(
          'button',
          { type: 'button', class: 'w-use', onclick: () => ctx.setUi(setMode(ctx.ui, { type: 'equip', id: eq.id })) },
          active ? 'Anuluj' : 'Użyj',
        )
      : null,
  );
}

function myHelperCard(hp: WireHelper, ctx: WireTableCtx, big = false): HTMLElement {
  return h(
    `div.w-helper.mine${hp.used ? '.used' : ''}${big ? '.big' : ''}`,
    {
      id: big ? `big-${helperId(hp.seat)}` : helperId(hp.seat),
      title: `${hp.name} (${hp.used ? 'użyty' : 'gotowy'}) – ${hp.description}`,
      'data-seat': hp.seat,
      'data-helper': hp.id,
      'data-used': hp.used ? '1' : '0',
    },
    h(
      'div.w-card',
      big ? {} : { role: 'button', tabindex: 0, onclick: () => openCard({ kind: 'helper', seat: hp.seat }, ctx) },
      helperFlip(hp, ctx, big ? 'helper-mine-large' : 'helper-mine'),
    ),
  );
}

/** The enlarged card (tap anywhere to close). */
function cardOverlay(ctx: WireTableCtx): HTMLElement | null {
  const c = tbl.card;
  if (!c) return null;
  const v = ctx.state.view;
  const close = () => openCard(null, ctx);
  let body: HTMLElement | null = null;
  if (c.kind === 'mission' && ctx.mission) {
    const f = missionFlip(ctx.mission, tbl.missionBack, true);
    const card = h('div.w-card.w-mission.big', { 'data-mission': ctx.mission.id }, f);
    card.addEventListener('click', (e) => {
      e.stopPropagation();
      tbl.missionBack = !tbl.missionBack;
      f.classList.toggle('flipped', tbl.missionBack);
      card.dataset.side = tbl.missionBack ? 'back' : 'front';
    });
    card.dataset.side = tbl.missionBack ? 'back' : 'front';
    body = h(
      'div.w-big-wrap',
      card,
      h('button', { type: 'button', class: 'w-rules-btn', onclick: (e: Event) => (e.stopPropagation(), (tbl.side = 'rules'), openCard(null, ctx)) }, 'Pełne zasady'),
    );
  } else if (c.kind === 'helper') {
    const hp = v.helpers.find((x) => x.seat === c.seat);
    if (hp) {
      const usable = helperUsable(hp, v, ctx.state.legal);
      body = h(
        'div.w-big-wrap',
        h(`div.w-helper${hp.used ? '.used' : ''}.big`, { 'data-used': hp.used ? '1' : '0', 'data-seat': hp.seat }, h('div.w-card', helperFlip(hp, ctx, 'helper-overlay'))),
        h(
          'div.w-big-cap',
          h('b', `${helperOwner(hp, ctx)}: ${hp.name}`),
          h(`span.w-used-badge${hp.used ? '.used' : '.ready'}`, hp.used ? 'użyty' : 'gotowy'),
        ),
        usable
          ? h(
              'button',
              {
                type: 'button',
                class: 'primary w-helper-use',
                onclick: (e: Event) => {
                  e.stopPropagation();
                  // Using the helper starts the double detector: close the zoom and the drawer, pick the wires.
                  tbl.card = null;
                  tbl.helpersOpen = false;
                  ctx.setUi(setMode(ctx.ui, { type: 'detector' }));
                },
              },
              'Użyj',
            )
          : null,
      );
    }
  } else if (c.kind === 'equipment') {
    const eq = v.equipment.find((x) => x.id === c.id);
    if (eq) {
      const usable = v.active === v.player && !v.outcome ? usableEquipment(ctx.state.legal) : new Set<string>();
      body = h('div.w-big-wrap', equipmentCard(eq, ctx, usable, true));
    }
  }
  if (!body) return null;
  return h(
    'div.w-overlay.card',
    { onclick: close },
    body,
    h('button', { type: 'button', class: 'w-close', onclick: close, 'aria-label': 'Zamknij' }, '×'),
  );
}

// ---- The middle: track and fuse ----

function centre(ctx: WireTableCtx): HTMLElement {
  const v = ctx.state.view;
  const drawer = helperDrawer(ctx);
  const pool = poolTab(ctx);
  return h(
    `div.w-centre${v.marking && !v.outcome ? '.marking' : ''}`,
    h('div.w-track', { id: 'w-track', title: 'Postęp cięcia' }, svgSpan('w-track-svg', trackSvg(buildTrack(v)))),
    h(
      'div.w-failures',
      { id: FAILURES_ID, title: `Porażki: ${v.failures} z ${v.failure_limit}`, 'data-failures': v.failures, 'data-limit': v.failure_limit },
      svgSpan('w-fuse', fuseSvg(v.failures, v.failure_limit)),
    ),
    // The two tabs sit one above the other in the right gutter, at the top edge of the middle.
    drawer,
    pool,
  );
}

// ---- The helper drawer: a tab above the progress track ----

/**
 * All helper cards enlarged at once (mine first), with whose they are and whether
 * they are used. It slides out of a tab at the right edge, over the area above
 * the progress track (the track itself stays visible). A tap on a card enlarges
 * it alone, with the "Użyj" button when I can use it now.
 */
function helperDrawer(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  if (!v.helpers.length) return null;
  const toggle = () => {
    tbl.helpersOpen = !tbl.helpersOpen;
    ctx.setUi(ctx.ui);
  };
  const list = [...v.helpers].sort((a, b) => Number(b.seat === v.player) - Number(a.seat === v.player) || a.seat - b.seat);
  const ready = list.filter((x) => !x.used).length;
  return h(
    `div.w-hd-wrap${tbl.helpersOpen ? '.open' : ''}`,
    h(
      'button',
      { type: 'button', class: 'w-hd-tab', 'aria-expanded': tbl.helpersOpen, 'aria-controls': 'w-helpers', title: 'Pomocnicy: karty wszystkich graczy', onclick: toggle },
      h('span.w-hd-ico'),
      h('span.w-hd-label', 'Pomocnicy'),
      h('b.w-hd-left', { title: 'Gotowi pomocnicy' }, String(ready)),
    ),
    h(
      'div.w-hd',
      { id: 'w-helpers', 'data-open': tbl.helpersOpen ? '1' : '0' },
      list.map((hp) => {
        const usable = helperUsable(hp, v, ctx.state.legal);
        return h(
          `button.w-hd-item${hp.used ? '.used' : '.ready'}${hp.seat === v.player ? '.mine' : ''}${usable ? '.usable' : ''}`,
          {
            type: 'button',
            id: `hd-${helperId(hp.seat)}`,
            'data-seat': hp.seat,
            'data-helper': hp.id,
            'data-used': hp.used ? '1' : '0',
            title: `${helperOwner(hp, ctx)}: ${hp.name} (${hp.used ? 'użyty' : 'gotowy'}) – ${hp.description}`,
            onclick: () => openCard({ kind: 'helper', seat: hp.seat }, ctx),
          },
          h('span.w-card', helperFlip(hp, ctx, 'helper-drawer')),
          h('span.w-hd-who', helperOwner(hp, ctx)),
          h('span.w-hd-name', hp.name),
          h(`span.w-used-badge${hp.used ? '.used' : '.ready'}`, hp.used ? 'użyty' : 'gotowy'),
        );
      }),
    ),
  );
}

// ---- The token pool: a tab at the edge ----

function wireChip(key: string): HTMLElement {
  const el = h('span.w-chip', { 'data-wire': key });
  el.innerHTML = wireChipSvg(key);
  return el;
}

function poolTab(ctx: WireTableCtx): HTMLElement | null {
  const v = ctx.state.view;
  const pool = tokenPool(v);
  if (!pool.length) return null;
  const left = pool.reduce((s, p) => s + p.left, 0);
  const toggle = () => {
    tbl.poolOpen = !tbl.poolOpen;
    ctx.setUi(ctx.ui);
  };
  return h(
    `div.w-pool-wrap${tbl.poolOpen ? '.open' : ''}`,
    h(
      'button',
      { type: 'button', class: 'w-pool-tab', 'aria-expanded': tbl.poolOpen, title: 'Pula żetonów', onclick: toggle },
      h('span.w-pool-ico'),
      h('span.w-pool-label', 'Żetony'),
      h('b.w-pool-left', String(left)),
    ),
    h(
      'div.w-pool',
      { id: POOL_ID, 'data-open': tbl.poolOpen ? '1' : '0' },
      pool.map((p) =>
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
        ),
      ),
    ),
  );
}

// ---- The table ----

/**
 * The table (a stage with the arc, the middle, my seat, the edge cards and the
 * pool) plus the overlays: a zoomed stand or an enlarged card.
 * `picks` says which wires glow and which are selected.
 */
export function tableView(ctx: WireTableCtx, picks: Picks): HTMLElement {
  const v: WireView = ctx.state.view;
  if (tbl.room !== ctx.room) {
    tbl.room = ctx.room;
    tbl.zoomed = null;
    tbl.card = null;
    tbl.poolOpen = false;
    tbl.helpersOpen = false;
  }
  const seats = v.announced.length;
  const stands = buildStands(v, ctx.text.name, ctx.spectator);
  const others = arcOrder(stands, v.player, seats);
  const mine = myStands(stands, v.player);
  const pos = arcPositions(others.length);
  const standAt = (s: StandModel, i: number): HTMLElement => {
    const el = standTray(s, true, picks, ctx);
    el.style.setProperty('--rot', `${pos[i].rotate}deg`);
    el.style.setProperty('--drop', String(pos[i].drop));
    el.style.setProperty('--slots', String(s.slots.length));
    el.dataset.angle = String(pos[i].angle);
    return el;
  };
  // The stands of one seat stay in one group (a seat holding two lies side by side).
  const groups: { seat: number; list: { s: StandModel; i: number }[] }[] = [];
  others.forEach((s, i) => {
    const last = groups[groups.length - 1];
    if (last && last.seat === s.seat) last.list.push({ s, i });
    else groups.push({ seat: s.seat, list: [{ s, i }] });
  });
  const arc = h(
    'div.w-arc',
    { 'data-stands': others.length },
    groups.map((g) =>
      h(
        `div.w-zone.z-top${!v.outcome && g.list.some((x) => x.s.active) ? '.active' : ''}`,
        { id: seatId(g.seat), 'data-place': 'top', 'data-seats': g.seat, style: { flex: `${g.list.reduce((n, x) => n + x.s.slots.length, 0)} 1 0` } },
        g.list.map((x) => standAt(x.s, x.i)),
      ),
    ),
  );
  // Numbers for wire.css to size the cells and to leave room for the turned stands (see arcSwing).
  arc.style.setProperty('--wires', String(others.reduce((n, s) => n + s.slots.length, 0)));
  arc.style.setProperty('--stand-wires', String(others.reduce((n, s) => Math.max(n, s.slots.length), 0)));
  arc.style.setProperty('--swing', String(arcSwing(pos)));

  const big = tbl.zoomed === null ? undefined : stands.find((s) => s.stand === tbl.zoomed);
  const usable = v.active === v.player && !v.outcome ? usableEquipment(ctx.state.legal) : new Set<string>();
  const myHelper = v.helpers.find((x) => x.seat === v.player);
  const bottom = h(
    `div.w-zone.z-bottom.mine${!v.outcome && v.active === v.player ? '.active' : ''}`,
    { id: seatId(v.player), 'data-place': 'bottom', 'data-seats': v.player },
    h('div.w-mine-stands', mine.map((s) => standTray(s, false, picks, ctx))),
    myHelper ? myHelperCard(myHelper, ctx) : null,
    // The confirm pill floats above my stand (in the zoom panel while a stand is zoomed: the panel would cover it).
    big ? null : actionBar(ctx),
  );
  const edge = h('div.w-edge', missionEdge(ctx), v.equipment.map((eq) => equipmentCard(eq, ctx, usable)));

  const stage = h(
    'div.w-stage',
    { id: 'w-table' },
    edge,
    arc,
    centre(ctx),
    bottom,
  );
  if (big) {
    const close = () => ((tbl.zoomed = null), ctx.setUi(ctx.ui));
    const zoomHelper = v.helpers.find((hp) => hp.seat === big.seat);
    stage.append(
      // A panel (not a full-screen cover): the wires in it can still be tapped and the confirm pill sits in its head.
      h(
        'section.w-overlay.w-zoom',
        { 'aria-label': `Powiększony stojak: ${big.title}` },
        h('div.w-zoom-head', h('b', `Powiększenie: ${big.title}`), actionBar(ctx), h('button', { type: 'button', onclick: close }, 'Zamknij')),
        h('div.w-zoom-body', standTray(big, false, picks, ctx, { idPrefix: 'z', zoomPanel: true }), zoomHelper ? zoomedHelper(zoomHelper, ctx) : null),
      ),
    );
  } else {
    tbl.zoomed = null;
  }
  const cardView = cardOverlay(ctx);
  if (cardView) stage.append(cardView);
  return stage;
}
