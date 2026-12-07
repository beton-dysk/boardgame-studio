// The compact action controls of the wire-coop table. There is no bottom bar:
//   - the confirm/cancel pill (`actionBar`) floats above my own stand while a move
//     is being built (it never covers the stand itself),
//   - the solo cut and the announcement start from small buttons in the head of my
//     own tray (`trayActions`),
//   - using a helper starts from the card zoom (wire-table.ts).
// All texts come from wire.ts.

import { h } from './dom';
import type { WireMove } from './types';
import {
  announceReady,
  initialUi,
  isMarking,
  nextStep,
  ownText,
  readyMove,
  setMode,
  soloCutWires,
  spotText,
  stepHint,
  wireText,
} from './wire';
import { wireChipSvg } from './wire-svg';
import type { WireTableCtx } from './wire-ui';

function ownValue(ctx: WireTableCtx, stand: number, slot: number): string | null {
  const key = ctx.state.view.stands[stand]?.[slot]?.wire;
  return key ? wireText(key) : null;
}

/** What the confirm button says for the current picks. */
function confirmLabel(ctx: WireTableCtx, ready: WireMove | null): string {
  const { ui, text, state } = ctx;
  if (!ready) {
    return nextStep(ui, state.legal) === 'own' ? 'Wybierz swój kabel' : 'Wybierz kabel';
  }
  const own = ui.owns.map((o) => `${ownText(text, o)} = ${ownValue(ctx, o.stand, o.slot) ?? '?'}`).join(' i ');
  const target = ui.picks.map((p) => spotText(text, p));
  switch (ready.kind) {
    case 'solo_cut':
      return `Potwierdź: przetnij wszystkie kable ${wireText(ready.wire)}`;
    case 'mark':
      return `Potwierdź: oznacz ${own}`;
    case 'announce':
      return `Potwierdź: ujawnij ${own}`;
    case 'guess':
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

/**
 * The confirm/cancel pill. It exists only while it is needed: during the setup
 * mark, and once a mode (helper, card, announcement, solo cut) or a pick is
 * pending on my turn. A plain idle turn has no bar at all.
 */
export function actionBar(ctx: WireTableCtx): HTMLElement | null {
  const { state, ui } = ctx;
  const v = state.view;
  const legal = state.legal;
  if (v.outcome || v.active !== v.player) return null;
  const marking = isMarking(legal);
  const idle = ui.picks.length === 0 && ui.owns.length === 0;
  if (!marking && ui.mode.type === 'guess' && idle) return null;
  const ready = readyMove(ui, legal);
  const hint = stepHint(ui, legal, v.equipment);
  return h(
    'div.w-act.mine',
    { role: 'group', 'aria-label': 'Potwierdzenie ruchu', title: hint },
    // The confirm label already names what is picked; the small hint only guides the next tap.
    ready ? null : h('span.w-hint', { 'data-step': nextStep(ui, legal) }, hint),
    h('button.primary.w-confirm', { type: 'button', disabled: !ready, onclick: () => ready && ctx.act(ready) }, confirmLabel(ctx, ready)),
    marking && idle ? null : h('button', { type: 'button', class: 'w-cancel', onclick: () => ctx.setUi(initialUi()) }, 'Anuluj'),
  );
}

/**
 * Small buttons in the head of my own tray: the solo cut (one chip per value I
 * hold in full; a tap asks for confirmation) and the announcement. Only on an
 * idle plain turn: once something is pending, the pill takes over.
 */
export function trayActions(ctx: WireTableCtx): HTMLElement | null {
  const { state, ui } = ctx;
  const v = state.view;
  const legal = state.legal;
  if (v.outcome || v.active !== v.player || isMarking(legal)) return null;
  if (ui.mode.type !== 'guess' || ui.picks.length || ui.owns.length) return null;
  const solo = soloCutWires(legal);
  const announce = announceReady(legal);
  if (!solo.length && !announce) return null;
  return h(
    'span.w-tray-acts',
    solo.length
      ? h(
          'span.w-solo',
          h('span.w-solo-label', 'Przetnij sam(a):'),
          solo.map((key) => {
            const el = h('button', {
              type: 'button',
              class: 'w-solo-cut',
              title: `Przetnij samodzielnie wszystkie kable ${wireText(key)}`,
              'aria-label': `Przetnij samodzielnie wszystkie kable ${wireText(key)}`,
              'data-wire': key,
              onclick: () => ctx.setUi(setMode(ui, { type: 'solo', wire: key })),
            });
            el.innerHTML = wireChipSvg(key);
            return el;
          }),
        )
      : null,
    announce
      ? h('button', { type: 'button', class: 'w-announce', title: 'Ujawnij jeden swój kabel', onclick: () => ctx.setUi(setMode(ui, { type: 'announce' })) }, 'Ujawnij kabel')
      : null,
  );
}
