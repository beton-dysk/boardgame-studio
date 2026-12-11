// Seat picker of the create-room forms: seat 1 is you, the others can be bots.
import { h } from './dom';

/** The picker element and `redraw`, to call when the number of seats changes. `bots` is edited in place. */
export function seatPicker(seats: () => number, bots: Set<number>): { el: HTMLElement; redraw: () => void } {
  const el = h('div.seat-pick');
  const redraw = () => {
    el.replaceChildren(
      ...Array.from({ length: seats() }, (_, i) =>
        i === 0
          ? h('div.seat-opt', h('span', 'Miejsce 1'), h('b', 'Ty'))
          : h(
              'label.seat-opt',
              h('span', `Miejsce ${i + 1}`),
              h(
                'span.toggle',
                h('input', {
                  type: 'checkbox',
                  checked: bots.has(i),
                  onchange: (e: Event) => {
                    if ((e.target as HTMLInputElement).checked) bots.add(i);
                    else bots.delete(i);
                  },
                }),
                ' bot',
              ),
            ),
      ),
    );
  };
  redraw();
  return { el, redraw };
}
