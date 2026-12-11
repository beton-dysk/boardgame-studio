// boardgame-studio web client: one tab per game (civ-draft, wire-coop), each
// with a lobby, a table and an end screen.
// Routes: `/` (the lobby of the last used tab), `/g/<game>` (the lobby of one
// game) and `/r/<code>` (a room; the room says which game it plays).

import './tokens.css';
import './style.css';
import './wire.css';
import './lab.css';
import './devices/devices.css';
import { leaveLab, renderLab } from './lab';
import { forge, type Forge } from './cardforge';
import { loadCards } from './data';
import { h } from './dom';
import { DEFAULT_GAME, isGameId, roomGame, TABS, tabOf, wireGame, type GameTab } from './games';
import { ApiError, createRoom, getRoom, listGames, loadToken, Session, type CreateRoomReq } from './net';
import { renderTable, WIDE_QUERY, type TableCtx } from './table';
import { resolveStyle } from './theme';
import {
  isWireState,
  type GameId,
  type GameInfo,
  type RoomInfo,
  type ScoreBreakdown,
  type ServerMsg,
  type Sides,
  type StateMsg,
  type WireStateMsg,
} from './types';
import { hideFeed } from './wire-feed';
import { initialUi, renderWireTable, wireCreateForm, type WireTableCtx } from './wire-ui';
import { missionName } from './games';
import { equipmentName, type WireUi } from './wire';

const root = document.getElementById('app')!;

const STYLE_KEY = 'bgs:style';
const NAME_KEY = 'bgs:name';
const TAB_KEY = 'bgs:tab';

interface RoomState {
  code: string;
  session: Session | null;
  info: RoomInfo | null;
  seat: number | null;
  state: StateMsg | WireStateMsg | null;
  /** civ-draft: the final scores. (wire-coop ends in `state.view.outcome`.) */
  over: { scores: ScoreBreakdown[]; winners: number[] } | null;
  /** A stopping error (room gone, seat taken over…). */
  fatal: { code: string; message: string } | null;
  /** A passing error shown as a toast. */
  notice: string | null;
  connected: boolean;
  /** civ-draft: the server's card list, fetched once the game has started. */
  cards: 'idle' | 'loading' | 'ready';
  /** civ-draft: the card shown in the choice sheet. */
  selected: number | null;
  /** wire-coop: the picks of the move being built. */
  ui: WireUi;
}

const app = {
  forge: null as Forge | null,
  style: localStorage.getItem(STYLE_KEY) ?? '',
  room: null as RoomState | null,
  /** `GET /api/games`: null while loading or after a failure. */
  games: null as GameInfo[] | null,
  gamesFailed: false,
};

function loadGames(): void {
  app.gamesFailed = false;
  listGames()
    .then((games) => (app.games = games))
    .catch(() => (app.gamesFailed = true))
    .finally(render);
}

// The tab survives a reload: `/g/<game>` carries it, and `/` falls back to the last one used.

function rememberTab(id: GameId): void {
  try {
    localStorage.setItem(TAB_KEY, id);
  } catch {
    /* storage blocked: the URL still carries the tab */
  }
}

function currentTab(): GameTab {
  const m = /^\/g\/([a-z-]+)\/?$/.exec(location.pathname);
  if (m && isGameId(m[1])) {
    rememberTab(m[1]);
    return tabOf(m[1]);
  }
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(TAB_KEY);
  } catch {
    /* ignore */
  }
  return tabOf(isGameId(stored) ? stored : DEFAULT_GAME);
}

// ---- Routing ----

function isLabPath(): boolean {
  return /^\/lab\/?$/.test(location.pathname);
}

function isDevicesPath(): boolean {
  return /^\/devices\/?$/.test(location.pathname);
}

function isMissionTvPath(): boolean {
  return /^\/mission\/tv\/?$/.test(location.pathname);
}

function isMissionControllerPath(): boolean {
  return /^\/mission\/controller\/?$/.test(location.pathname);
}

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
// The civ-draft table has a wide and a stacked layout: redraw when the screen crosses the line (rotation, resize).
window.matchMedia(WIDE_QUERY).addEventListener('change', () => render());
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
    cards: 'idle',
    selected: null,
    ui: initialUi(),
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
      if (!r.state || msg.step !== r.state.step) {
        r.selected = null;
        r.ui = initialUi();
      }
      r.state = msg;
      // The server only changes its cards when a game starts, so once per room is enough.
      if (!isWireState(msg) && r.cards === 'idle') {
        r.cards = 'loading';
        void loadCards().then(() => {
          r.cards = 'ready';
          if (app.room === r) render();
        });
      }
      break;
    case 'game_over':
      // wire-coop reads its end from `view.outcome`; this is the civ-draft scores.
      if ('outcome' in msg) break;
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
  if (isLabPath()) {
    renderLab(root);
    return;
  }
  if (isDevicesPath()) {
    void import('./devices/devices').then((m) => m.renderDevices(root));
    return;
  }
  if (isMissionTvPath()) {
    // The TV page owns the whole screen and redraws itself; render it once per navigation.
    if (!root.querySelector('.mission-tv')) void import('./mission/tv').then((m) => m.renderTv(root));
    return;
  }
  if (isMissionControllerPath()) {
    if (!root.querySelector('.mc')) void import('./mission/controller').then((m) => m.renderController(root));
    return;
  }
  leaveLab();
  if (root.querySelector('.dev-page')) void import('./devices/devices').then((m) => m.leaveDevices());
  root.replaceChildren();
  const r = app.room;
  if (!r) root.append(homeView());
  else root.append(roomView(r));
  // The play-by-play feed belongs to the wire table only.
  if (!root.querySelector('main.table.wire')) hideFeed();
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

/** The slim page header: brand, (on the home page) the game tabs, title, connection dot, card style. */
function header(title: string, extra?: Node | null, game: GameId = DEFAULT_GAME, withTabs = false): HTMLElement {
  const home = `/g/${game}`;
  return h(
    `header.top${withTabs ? '.with-tabs' : ''}`,
    h('a.brand', { href: home, onclick: (e: Event) => (e.preventDefault(), navigate(home)) }, tabOf(game).brand),
    withTabs ? tabsNav(game) : null,
    h('div.title', title),
    extra ?? null,
    h('a.lab-link', { href: '/lab', onclick: (e: Event) => (e.preventDefault(), navigate('/lab')) }, 'Lab'),
    h('a.lab-link', { href: '/devices', onclick: (e: Event) => (e.preventDefault(), navigate('/devices')) }, 'Urządzenia'),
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

function tabsNav(active: GameId): HTMLElement {
  return h(
    'nav.tabs',
    { role: 'tablist', 'aria-label': 'Gry' },
    TABS.map((t) =>
      h(
        `a.tab${t.id === active ? '.active' : ''}`,
        {
          href: `/g/${t.id}`,
          role: 'tab',
          'aria-selected': t.id === active ? 'true' : 'false',
          'data-game': t.id,
          onclick: (e: Event) => (e.preventDefault(), navigate(`/g/${t.id}`)),
        },
        t.label,
      ),
    ),
  );
}

function homeView(): HTMLElement {
  const tab = currentTab();
  const nameInput = nameField();
  const create = tab.id === 'wire-coop' ? wireCreate(nameInput) : civCreate(nameInput);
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
  return h('div.page', header(tab.title, null, tab.id, true), h('main.home', { 'data-game': tab.id }, create, join));
}

/** Creates a room, remembers the name and opens the room. Throws for the form to show. */
async function createAndEnter(req: CreateRoomReq, name: string): Promise<void> {
  localStorage.setItem(NAME_KEY, name);
  const info = await createRoom(req);
  history.pushState(null, '', `/r/${info.room}`);
  route(name || null);
}

function wireCreate(nameInput: HTMLInputElement): HTMLElement {
  return wireCreateForm({
    game: wireGame(app.games),
    loadFailed: app.gamesFailed,
    nameInput,
    create: createAndEnter,
    reload: () => (app.games || !app.gamesFailed ? render() : loadGames()),
  });
}

function civCreate(nameInput: HTMLInputElement): HTMLElement {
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
        error.textContent = '';
        try {
          const bots = [...form.bots].filter((b) => b > 0 && b < form.seats).sort((a, b) => a - b);
          await createAndEnter({ game: 'civ-draft', seats: form.seats, bots, sides: form.sides }, name);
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

  return create;
}

/** A bot seat: set up as one, or left empty when the game started (bots fill it). */
function isBotSeat(info: RoomInfo | null, seat: number): boolean {
  const s = info?.seats[seat];
  return s?.kind === 'bot' || (info != null && info.status !== 'lobby' && s != null && !s.taken);
}

function seatName(info: RoomInfo | null, seat: number): string {
  const s = info?.seats[seat];
  if (s?.name) return s.name;
  if (isBotSeat(info, seat)) return `Bot ${seat + 1}`;
  return `Gracz ${seat + 1}`;
}

/** The game a room plays: from its state when there is one, else from the room info. */
function gameOf(r: RoomState): GameId {
  if (r.state) return isWireState(r.state) ? 'wire-coop' : 'civ-draft';
  return roomGame(r.info);
}

/** A new room with the settings of the one that just ended; the others get the new link from the lobby. */
async function playAgain(r: RoomState, st: WireStateMsg): Promise<void> {
  const info = r.info;
  const seats = info?.seats.length ?? st.view.announced.length;
  const botCount = Math.min(seats - 1, info ? info.seats.filter((_, i) => isBotSeat(info, i)).length : seats - 1);
  const config = info?.config ?? { mission: st.view.mission, equipment: st.view.equipment.map((e) => e.id) };
  const bots = Array.from({ length: botCount }, (_, i) => seats - botCount + i);
  try {
    await createAndEnter({ game: 'wire-coop', seats, bots, config }, localStorage.getItem(NAME_KEY) ?? '');
  } catch (err) {
    toast(r, `Nie udało się utworzyć pokoju: ${(err as Error).message}`);
    render();
  }
}

function wireTableCtx(r: RoomState, st: WireStateMsg): WireTableCtx {
  const wire = wireGame(app.games);
  return {
    state: st,
    room: r.code,
    ui: r.ui,
    text: {
      me: st.view.player,
      owners: st.view.owners,
      name: (seat) => seatName(r.info, seat),
      isBot: (seat) => isBotSeat(r.info, seat),
      equipment: st.view.equipment,
    },
    mission: wire?.options.missions?.find((m) => m.id === st.view.mission) ?? null,
    componentDeck: (kind, id) => wire?.options[kind]?.find((card) => card.id === id)?.card_forge_deck,
    cardForgeDecks: wire?.options.card_forge_decks,
    setUi: (ui) => {
      r.ui = ui;
      render();
    },
    act: (move) => {
      r.ui = initialUi();
      if (!r.session?.send({ type: 'act', move })) toast(r, 'Brak połączenia, spróbuj za chwilę.');
      render();
    },
    playAgain: () => void playAgain(r, st),
    newGame: () => navigate('/g/wire-coop'),
  };
}

function roomView(r: RoomState): HTMLElement {
  const game = gameOf(r);
  const dot = h(`span.conn${r.connected ? '.on' : ''}`, { title: r.connected ? 'Połączono' : 'Brak połączenia' });
  const page = h('div.page');
  if (r.fatal) {
    page.append(
      header(`Pokój ${r.code}`, null, game),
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
        h('p', h('a', { href: `/g/${game}`, onclick: (e: Event) => (e.preventDefault(), navigate(`/g/${game}`)) }, 'Nowa gra')),
      ),
    );
    return page;
  }
  if (r.seat === null || !r.session) {
    page.append(header(`Pokój ${r.code}`, null, game), joinView(r));
    return page;
  }
  if (!r.state) {
    page.append(header(`Pokój ${r.code}`, dot, game), lobbyView(r));
  } else if (isWireState(r.state)) {
    const v = r.state.view;
    const title = v.outcome ? 'Koniec gry' : `Kable · akcja ${v.turn + 1}`;
    // Like civ-draft, the Kable table fills the screen on wide screens (no page scroll).
    page.classList.add('table-mode');
    page.append(header(title, dot, 'wire-coop'), renderWireTable(wireTableCtx(r, r.state)));
  } else if (r.cards !== 'ready') {
    page.append(header(`Pokój ${r.code}`, dot), h('main.card-box.center', h('p', 'Wczytywanie kart…')));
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
      newGame: () => navigate('/g/civ-draft'),
    };
    const v = r.state.view;
    const title = r.over ? 'Koniec gry' : `Epoka ${['I', 'II', 'III'][v.age - 1]} · tura ${Math.min(v.turn, 6)}/6`;
    // The civ-draft table opts into the full-screen table layout (no page scroll on wide screens).
    page.classList.add('table-mode');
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
      h('p', h('a', { href: `/g/${gameOf(r)}`, onclick: (e: Event) => (e.preventDefault(), navigate(`/g/${gameOf(r)}`)) }, 'Nowa gra')),
    );
  }
  const free = info.seats.filter((s) => s.kind === 'human' && !s.taken).length;
  const nameInput = nameField();
  return h(
    'main.join',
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

/** One line on the room's wire-coop settings, from the public `config`. */
function wireSettings(info: RoomInfo): HTMLElement | null {
  if (!info.config) return null;
  const wire = wireGame(app.games);
  const mission = wire?.options.missions?.find((m) => m.id === info.config!.mission);
  const cards = info.config.equipment.map((id) => {
    const c = wire?.options.equipment?.find((e) => e.id === id);
    return c ? equipmentName(c) : id;
  });
  return h(
    'p.hint.room-settings',
    `${mission ? missionName(mission) : `Misja: ${info.config.mission}`} · wyposażenie: ${cards.length ? cards.join(', ') : 'brak'}`,
  );
}

function lobbyView(r: RoomState): HTMLElement {
  const info = r.info;
  const link = `${location.origin}/r/${r.code}`;
  const hostConnected = info?.host != null && info.seats[info.host]?.connected;
  const canStart = info != null && (info.host === r.seat || !hostConnected);
  const copy = async () => {
    try {
      if (navigator.share) await navigator.share({ title: tabOf(gameOf(r)).title, url: link });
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
    'main.lobby',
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
      info ? wireSettings(info) : null,
      info?.seats.some((s) => s.kind === 'human' && !s.taken) ? h('p.hint', 'Wolne miejsca zajmą boty.') : null,
      canStart
        ? h('button.primary', { onclick: () => r.session?.send({ type: 'start' }), disabled: !r.connected }, 'Rozpocznij grę')
        : h('p.hint', 'Czekamy, aż gospodarz rozpocznie grę.'),
    ),
  );
}

// ---- Boot ----

loadGames();
forge().then((f) => {
  app.forge = f;
  if (f) app.style = resolveStyle(app.style, f.styles);
  render();
});

route();
