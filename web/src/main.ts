// boardgame-studio web client: lobby, table and scores of civ-draft games.
// Routes: `/` (create or join a room) and `/r/<code>` (the room).

import './style.css';
import { forge, type Forge } from './cardforge';
import { h } from './dom';
import { ApiError, createRoom, getRoom, loadToken, Session } from './net';
import { renderTable, type TableCtx } from './table';
import type { RoomInfo, ScoreBreakdown, ServerMsg, Sides, StateMsg } from './types';

const root = document.getElementById('app')!;

const STYLE_KEY = 'bgs:style';
const NAME_KEY = 'bgs:name';

interface RoomState {
  code: string;
  session: Session | null;
  info: RoomInfo | null;
  seat: number | null;
  state: StateMsg | null;
  over: { scores: ScoreBreakdown[]; winners: number[] } | null;
  /** A stopping error (room gone, seat taken over…). */
  fatal: { code: string; message: string } | null;
  /** A passing error shown as a toast. */
  notice: string | null;
  connected: boolean;
  selected: number | null;
}

const app = {
  forge: null as Forge | null,
  style: localStorage.getItem(STYLE_KEY) ?? '',
  room: null as RoomState | null,
};

// ---- Routing ----

function roomCodeFromPath(): string | null {
  const m = /^\/r\/([A-Za-z0-9]{5})\/?$/.exec(location.pathname);
  return m ? m[1].toUpperCase() : null;
}

function navigate(path: string): void {
  history.pushState(null, '', path);
  route();
}

function route(name: string | null = null): void {
  const code = roomCodeFromPath();
  if (app.room && app.room.code !== code) {
    app.room.session?.close();
    app.room = null;
  }
  if (code && !app.room) enterRoom(code, name);
  render();
}

window.addEventListener('popstate', () => route());
document.addEventListener('visibilitychange', () => {
  const r = app.room;
  // Phones drop sockets in the background: reconnect as soon as the page is back.
  if (document.visibilityState === 'visible' && r?.session && !r.connected && !r.fatal) r.session.reopen();
});

// ---- Room session ----

function enterRoom(code: string, name: string | null): void {
  const r: RoomState = {
    code,
    session: null,
    info: null,
    seat: loadToken(code)?.seat ?? null,
    state: null,
    over: null,
    fatal: null,
    notice: null,
    connected: false,
    selected: null,
  };
  app.room = r;
  if (loadToken(code) || name) {
    connect(r, name);
  } else {
    // No seat yet: show the room and a join form.
    getRoom(code)
      .then((info) => {
        r.info = info;
        render();
      })
      .catch((e: unknown) => {
        const code = e instanceof ApiError ? e.code : 'error';
        r.fatal = { code, message: ERROR_TEXT[code] ?? `Błąd: ${(e as Error).message}` };
        render();
      });
  }
}

function connect(r: RoomState, name: string | null): void {
  r.session = new Session(
    r.code,
    name,
    (msg) => onMessage(r, msg),
    (connected) => {
      r.connected = connected;
      render();
    },
  );
  r.session.open();
}

const ERROR_TEXT: Record<string, string> = {
  room_not_found: 'Nie ma takiego pokoju (mógł wygasnąć).',
  room_full: 'Wszystkie miejsca są zajęte.',
  game_started: 'Gra już trwa, a ta przeglądarka nie ma w niej miejsca.',
  replaced: 'To miejsce otwarto w innym oknie lub na innym urządzeniu.',
  not_host: 'Tylko gospodarz może rozpocząć grę.',
  not_your_turn: 'Teraz nie wybierasz.',
  illegal_move: 'Ten ruch jest niedozwolony.',
  not_running: 'Gra nie trwa.',
};

function onMessage(r: RoomState, msg: ServerMsg): void {
  if (app.room !== r) return;
  switch (msg.type) {
    case 'joined':
      r.seat = msg.seat;
      r.fatal = null;
      break;
    case 'room': {
      const { type: _type, ...info } = msg;
      r.info = info;
      break;
    }
    case 'state':
      if (!r.state || msg.step !== r.state.step) r.selected = null;
      r.state = msg;
      break;
    case 'game_over':
      r.over = { scores: msg.scores, winners: msg.winners };
      break;
    case 'error': {
      const text = ERROR_TEXT[msg.code] ?? msg.message;
      if (['room_not_found', 'room_full', 'game_started', 'replaced'].includes(msg.code)) {
        r.fatal = { code: msg.code, message: text };
      } else {
        toast(r, text);
      }
      break;
    }
  }
  render();
}

function toast(r: RoomState, text: string): void {
  r.notice = text;
  setTimeout(() => {
    if (r.notice === text) {
      r.notice = null;
      render();
    }
  }, 4000);
}

// ---- Rendering ----

function render(): void {
  const scroll = window.scrollY;
  const hand = root.querySelector('.hand')?.scrollLeft ?? 0;
  root.replaceChildren();
  const r = app.room;
  if (!r) root.append(homeView());
  else root.append(roomView(r));
  window.scrollTo(0, scroll);
  const newHand = root.querySelector('.hand');
  if (newHand) newHand.scrollLeft = hand;
}

function styleSwitch(): HTMLElement | null {
  const styles = app.forge?.styles ?? [];
  if (styles.length < 2) return null;
  const current = app.style || styles[0].id;
  return h(
    'label.style-switch',
    h('span.sr', 'Styl kart'),
    h(
      'select',
      {
        'aria-label': 'Styl kart',
        onchange: (e: Event) => {
          app.style = (e.target as HTMLSelectElement).value;
          localStorage.setItem(STYLE_KEY, app.style);
          render();
        },
      },
      styles.map((s) => h('option', { value: s.id, selected: s.id === current }, s.label)),
    ),
  );
}

function header(title: string, extra?: Node | null): HTMLElement {
  return h(
    'header.top',
    h('a.brand', { href: '/', onclick: (e: Event) => (e.preventDefault(), navigate('/')) }, '9TG'),
    h('div.title', title),
    extra ?? null,
    styleSwitch(),
  );
}

// Form state survives redraws (e.g. when card-forge finishes loading).
const form = {
  seats: 4,
  bots: new Set([1, 2, 3, 4, 5, 6]),
  sides: 'random' as Sides,
  name: localStorage.getItem(NAME_KEY) ?? '',
  code: '',
};

function nameField(): HTMLInputElement {
  return h('input', {
    type: 'text',
    maxLength: 24,
    placeholder: 'Twoje imię',
    value: form.name,
    autocomplete: 'nickname',
    oninput: (e: Event) => (form.name = (e.target as HTMLInputElement).value),
  }) as HTMLInputElement;
}

function homeView(): HTMLElement {
  const nameInput = nameField();
  const seatList = h('div.seat-pick');
  const error = h('p.error');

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

  const create = h(
    'form.card-box',
    {
      onsubmit: async (e: Event) => {
        e.preventDefault();
        const name = nameInput.value.trim();
        localStorage.setItem(NAME_KEY, name);
        error.textContent = '';
        try {
          const bots = [...form.bots].filter((b) => b > 0 && b < form.seats).sort((a, b) => a - b);
          const info = await createRoom(form.seats, bots, form.sides);
          history.pushState(null, '', `/r/${info.room}`);
          route(name || null);
        } catch (err) {
          error.textContent = `Nie udało się utworzyć pokoju: ${(err as Error).message}`;
        }
      },
    },
    h('h2', 'Nowa gra'),
    h('label.field', h('span', 'Imię'), nameInput),
    h(
      'label.field',
      h('span', 'Liczba graczy'),
      h(
        'select',
        {
          onchange: (e: Event) => {
            form.seats = Number((e.target as HTMLSelectElement).value);
            drawSeats();
          },
        },
        [3, 4, 5, 6, 7].map((n) => h('option', { value: String(n), selected: n === form.seats }, String(n))),
      ),
    ),
    h('div.field', h('span', 'Kto gra (zaznacz boty)'), seatList),
    h(
      'label.field',
      h('span', 'Strona planszy cudu'),
      h(
        'select',
        { onchange: (e: Event) => (form.sides = (e.target as HTMLSelectElement).value as Sides) },
        h('option', { value: 'random', selected: form.sides === 'random' }, 'losowo'),
        h('option', { value: 'A', selected: form.sides === 'A' }, 'A'),
        h('option', { value: 'B', selected: form.sides === 'B' }, 'B'),
      ),
    ),
    h('button.primary', { type: 'submit' }, 'Utwórz pokój'),
    error,
  );

  const codeInput = h('input', {
    type: 'text',
    maxLength: 5,
    placeholder: 'KOD',
    autocapitalize: 'characters',
    class: 'code-input',
    value: form.code,
    oninput: (e: Event) => (form.code = (e.target as HTMLInputElement).value),
  }) as HTMLInputElement;
  const join = h(
    'form.card-box',
    {
      onsubmit: (e: Event) => {
        e.preventDefault();
        const code = codeInput.value.trim().toUpperCase();
        if (/^[A-Z0-9]{5}$/.test(code)) navigate(`/r/${code}`);
      },
    },
    h('h2', 'Dołącz do pokoju'),
    h('div.row', codeInput, h('button', { type: 'submit' }, 'Dołącz')),
  );

  return h('div.page', header('9 Twarzy Grupy'), h('main.home', create, join));
}

function seatName(info: RoomInfo | null, seat: number): string {
  const s = info?.seats[seat];
  if (s?.name) return s.name;
  if (s?.kind === 'bot' || (info && info.status !== 'lobby' && s && !s.taken)) return `Bot ${seat + 1}`;
  return `Gracz ${seat + 1}`;
}

function roomView(r: RoomState): HTMLElement {
  const dot = h(`span.conn${r.connected ? '.on' : ''}`, { title: r.connected ? 'Połączono' : 'Brak połączenia' });
  const page = h('div.page');
  if (r.fatal) {
    page.append(
      header(`Pokój ${r.code}`),
      h(
        'main.card-box.center',
        h('p', r.fatal.message),
        r.fatal.code === 'replaced'
          ? h(
              'button.primary',
              {
                onclick: () => {
                  r.fatal = null;
                  r.session?.reopen();
                  render();
                },
              },
              'Graj tutaj',
            )
          : null,
        h('p', h('a', { href: '/', onclick: (e: Event) => (e.preventDefault(), navigate('/')) }, 'Nowa gra')),
      ),
    );
    return page;
  }
  if (r.seat === null || !r.session) {
    page.append(header(`Pokój ${r.code}`), joinView(r));
    return page;
  }
  if (!r.state) {
    page.append(header(`Pokój ${r.code}`, dot), lobbyView(r));
  } else {
    const ctx: TableCtx = {
      look: { forge: app.forge, style: app.style || app.forge?.styles[0]?.id || '' },
      state: r.state,
      over: r.over,
      selected: r.selected,
      name: (seat) => seatName(r.info, seat),
      select: (card) => {
        r.selected = card;
        render();
      },
      act: (move) => {
        r.selected = null;
        if (!r.session?.send({ type: 'act', move })) toast(r, 'Brak połączenia, spróbuj za chwilę.');
        render();
      },
      newGame: () => navigate('/'),
    };
    const v = r.state.view;
    const title = r.over ? 'Koniec gry' : `Epoka ${['I', 'II', 'III'][v.age - 1]} · tura ${Math.min(v.turn, 6)}/6`;
    page.append(header(title, dot), renderTable(ctx));
  }
  if (r.notice) page.append(h('div.toast', r.notice));
  return page;
}

function joinView(r: RoomState): HTMLElement {
  const info = r.info;
  if (!info) return h('main.card-box.center', h('p', 'Wczytywanie pokoju…'));
  if (info.status !== 'lobby') {
    return h(
      'main.card-box.center',
      h('p', ERROR_TEXT.game_started),
      h('p', h('a', { href: '/', onclick: (e: Event) => (e.preventDefault(), navigate('/')) }, 'Nowa gra')),
    );
  }
  const free = info.seats.filter((s) => s.kind === 'human' && !s.taken).length;
  const nameInput = nameField();
  return h(
    'main',
    h(
      'form.card-box',
      {
        onsubmit: (e: Event) => {
          e.preventDefault();
          const name = nameInput.value.trim();
          localStorage.setItem(NAME_KEY, name);
          connect(r, name || null);
          render();
        },
      },
      h('h2', `Pokój ${info.room}`),
      seatList(info, null),
      free > 0
        ? [h('label.field', h('span', 'Imię'), nameInput), h('button.primary', { type: 'submit' }, 'Dołącz')]
        : h('p', ERROR_TEXT.room_full),
    ),
  );
}

function seatList(info: RoomInfo, me: number | null): HTMLElement {
  return h(
    'ul.seats',
    info.seats.map((s) =>
      h(
        'li',
        h(`span.conn${s.kind === 'bot' || s.connected ? '.on' : ''}`),
        h(
          'span.seat-name',
          s.kind === 'bot' ? `Bot ${s.seat + 1}` : s.taken ? seatName(info, s.seat) : 'wolne miejsce',
        ),
        s.seat === me ? h('em', ' (ty)') : null,
        s.seat === info.host ? h('span.badge', 'gospodarz') : null,
      ),
    ),
  );
}

function lobbyView(r: RoomState): HTMLElement {
  const info = r.info;
  const link = `${location.origin}/r/${r.code}`;
  const hostConnected = info?.host != null && info.seats[info.host]?.connected;
  const canStart = info != null && (info.host === r.seat || !hostConnected);
  const copy = async () => {
    try {
      if (navigator.share) await navigator.share({ title: '9 Twarzy Grupy', url: link });
      else {
        await navigator.clipboard.writeText(link);
        toast(r, 'Skopiowano link.');
        render();
      }
    } catch {
      /* share cancelled */
    }
  };
  return h(
    'main',
    h(
      'section.card-box',
      h('h2', 'Zaproś graczy'),
      h('p.room-code', r.code),
      h('div.row', h('input.link', { type: 'text', readOnly: true, value: link }), h('button', { onclick: copy }, 'Udostępnij')),
    ),
    h(
      'section.card-box',
      h('h2', 'Miejsca'),
      info ? seatList(info, r.seat) : h('p', 'Wczytywanie…'),
      info?.seats.some((s) => s.kind === 'human' && !s.taken) ? h('p.hint', 'Wolne miejsca zajmą boty.') : null,
      canStart
        ? h('button.primary', { onclick: () => r.session?.send({ type: 'start' }), disabled: !r.connected }, 'Rozpocznij grę')
        : h('p.hint', 'Czekamy, aż gospodarz rozpocznie grę.'),
    ),
  );
}

// ---- Boot ----

forge().then((f) => {
  app.forge = f;
  if (f && !f.styles.some((s) => s.id === app.style)) app.style = f.styles[0]?.id ?? '';
  render();
});

route();
