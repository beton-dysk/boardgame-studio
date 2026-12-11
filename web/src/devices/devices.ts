// The /devices panel: remote control of an ESP32 (LCD 16x2 + pins), see docs/devices-api.md.
// Reuses the lab login. GET /api/devices is refreshed every second; cards are updated in place
// so inputs keep focus while typing.

import { h } from '../dom';
import { labApi } from '../lab-api';
import {
  applyStatus, buildPutBody, clampInt, clampLine, fmtAgo, fmtUptime, freePins, inputValue, isInputMode,
  lcdLit, lcdPreview, LCD_COLS, makePin, MODE_LABELS, pinLabel, pinModes, removePin, setPin,
  type DeviceInfo, type Pin, type PinMode, type PutBody,
} from './logic';

const REFRESH_MS = 1000;
const DEBOUNCE_MS = 250;

interface Card {
  el: HTMLElement;
  update: (d: DeviceInfo) => void;
}

const st = {
  root: null as HTMLElement | null,
  mode: 'loading' as 'loading' | 'login' | 'ready' | 'disabled' | 'error',
  error: '',
  loginError: '',
  devices: [] as DeviceInfo[],
  cards: new Map<string, Card>(),
  timer: 0,
  gen: 0,
  newId: '',
};

class HttpError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`/api/devices${path}`, {
    method,
    credentials: 'same-origin',
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let json: unknown = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    /* non-JSON body */
  }
  if (!res.ok) {
    const e = ((json ?? {}) as { error?: { message?: string } }).error;
    throw new HttpError(res.status, e?.message ?? `HTTP ${res.status}`);
  }
  return json as T;
}

export function leaveDevices(): void {
  window.clearTimeout(st.timer);
  st.gen++;
  st.root = null;
  st.cards.clear();
}

export function renderDevices(root: HTMLElement): void {
  if (st.root === root && root.querySelector('.dev-page')) return;
  leaveDevices();
  st.root = root;
  st.mode = 'loading';
  draw();
  void refresh();
}

async function refresh(): Promise<void> {
  const gen = st.gen;
  window.clearTimeout(st.timer);
  try {
    const r = await api<{ devices: DeviceInfo[] }>('GET', '');
    if (gen !== st.gen) return;
    st.devices = r.devices;
    if (st.mode !== 'ready') {
      st.mode = 'ready';
      draw();
    } else sync();
  } catch (e) {
    if (gen !== st.gen) return;
    if (e instanceof HttpError && e.status === 401) {
      if (st.mode !== 'login') ((st.mode = 'login'), draw());
      return; // wait for the login, which restarts the refresh
    }
    const next = e instanceof HttpError && e.status === 404 ? 'disabled' : 'error';
    if (st.mode !== next) {
      st.mode = next;
      st.error = e instanceof Error ? e.message : String(e);
      draw();
    }
  }
  if (gen === st.gen) st.timer = window.setTimeout(() => void refresh(), REFRESH_MS);
}

// ---- Page ----

function draw(): void {
  const root = st.root;
  if (!root) return;
  st.cards.clear();
  let body: HTMLElement | null;
  if (st.mode === 'login') body = loginView();
  else if (st.mode === 'disabled') body = h('p.card-box', 'Panel urządzeń jest wyłączony na serwerze.');
  else if (st.mode === 'error') body = h('p.lab-err', `Błąd: ${st.error}`);
  else if (st.mode === 'loading') body = h('p.dev-muted', 'Ładowanie…');
  else body = h('div.dev-list');
  const list = body.classList.contains('dev-list') ? body : null;
  root.replaceChildren(
    h(
      'main.dev-page',
      h(
        'header.dev-top',
        h('a.brand', { href: '/', onclick: nav('/') }, '← Gry'),
        h('h1', 'Urządzenia (ESP32)'),
        h('a.lab-link', { href: '/lab', onclick: nav('/lab') }, 'Lab'),
      ),
      body,
      st.mode === 'ready' ? addDeviceForm() : null,
    ),
  );
  if (list) sync();
}

function nav(path: string) {
  return (e: Event) => {
    e.preventDefault();
    history.pushState(null, '', path);
    window.dispatchEvent(new PopStateEvent('popstate'));
  };
}

function loginView(): HTMLElement {
  const pw = h('input', { type: 'password', placeholder: 'Hasło', autocomplete: 'current-password' }) as HTMLInputElement;
  return h(
    'form.card-box.lab-login',
    {
      onsubmit: (e: Event) => {
        e.preventDefault();
        labApi
          .login(pw.value)
          .then(() => {
            st.loginError = '';
            st.mode = 'loading';
            draw();
            void refresh();
          })
          .catch((err: unknown) => {
            st.loginError = err instanceof Error ? err.message : String(err);
            draw();
          });
      },
    },
    h('h2', 'Urządzenia: logowanie'),
    h('div.row', pw, h('button', { type: 'submit' }, 'Zaloguj')),
    st.loginError ? h('p.lab-err', st.loginError) : null,
  );
}

function addDeviceForm(): HTMLElement {
  const input = h('input', {
    placeholder: 'id nowego urządzenia (a-z, 0-9, -)',
    maxlength: 32,
    pattern: '[a-z0-9-]{1,32}',
    value: st.newId,
    oninput: (e: Event) => (st.newId = (e.target as HTMLInputElement).value),
  }) as HTMLInputElement;
  return h(
    'form.dev-add',
    {
      onsubmit: (e: Event) => {
        e.preventDefault();
        const id = st.newId.trim();
        if (!/^[a-z0-9-]{1,32}$/.test(id)) return void toast('Id: 1-32 znaków a-z, 0-9, -');
        st.newId = '';
        input.value = '';
        void put(id, {});
      },
    },
    input,
    h('button', { type: 'submit' }, 'Dodaj urządzenie'),
  );
}

function sync(): void {
  const list = st.root?.querySelector('.dev-list');
  if (!list) return;
  const ids = st.devices.map((d) => d.id);
  for (const [id, c] of st.cards) {
    if (!ids.includes(id)) (c.el.remove(), st.cards.delete(id));
  }
  if (!st.devices.length && !list.querySelector('.dev-empty')) {
    list.append(h('p.dev-muted.dev-empty', 'Brak urządzeń. Włącz ESP32 albo dodaj id poniżej.'));
  } else if (st.devices.length) list.querySelector('.dev-empty')?.remove();
  for (const d of st.devices) {
    let c = st.cards.get(d.id);
    if (!c) {
      c = deviceCard(d.id);
      st.cards.set(d.id, c);
      list.append(c.el);
    }
    c.update(d);
  }
}

// ---- Sending ----

let toastTimer = 0;
function toast(msg: string): void {
  let el = document.querySelector('.dev-toast');
  if (!el) (el = h('div.dev-toast'), document.body.append(el));
  el.textContent = msg;
  el.classList.add('show');
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => el!.classList.remove('show'), 3500);
}

async function send(fn: () => Promise<unknown>): Promise<void> {
  try {
    await fn();
    await refresh();
  } catch (e) {
    if (e instanceof HttpError && e.status === 401) {
      st.mode = 'login';
      draw();
    } else toast(e instanceof Error ? e.message : String(e));
  }
}

function put(id: string, body: PutBody): Promise<void> {
  return send(() => api('PUT', `/${encodeURIComponent(id)}/state`, body));
}

function action(id: string, kind: string): Promise<void> {
  return send(() => api('POST', `/${encodeURIComponent(id)}/action`, { kind }));
}

function debounced(fn: () => void): () => void {
  let t = 0;
  return () => {
    window.clearTimeout(t);
    t = window.setTimeout(fn, DEBOUNCE_MS);
  };
}

// ---- Device card ----

function deviceCard(id: string): Card {
  let cur: DeviceInfo | null = null;

  const dot = h('span.dev-dot');
  const status = h('span.dev-badge');
  const info = h('dl.dev-info');

  // LCD
  const lcdRows = [h('div.dev-lcd-row'), h('div.dev-lcd-row')];
  const lcd = h('div.dev-lcd', lcdRows);
  const inputs = [0, 1].map((i) => {
    const counter = h('span.dev-counter', `0/${LCD_COLS}`);
    const input = h('input', {
      type: 'text',
      maxlength: LCD_COLS,
      autocomplete: 'off',
      'aria-label': `Linia ${i + 1}`,
      placeholder: `Linia ${i + 1}`,
      oninput: () => (counter.textContent = `${Array.from(input.value).length}/${LCD_COLS}`),
      onkeydown: (e: KeyboardEvent) => e.key === 'Enter' && (e.preventDefault(), sendLines()),
    }) as HTMLInputElement;
    return { input, counter };
  });
  const sendLines = () => {
    if (!cur) return;
    const lines = inputs.map((x) => clampLine(x.input.value));
    const body = buildPutBody(cur.state, { lcd: { ...cur.state.lcd, lines }, pins: cur.state.pins });
    if (body) void put(id, body);
  };
  const backlight = h('input', {
    type: 'checkbox',
    onchange: () => cur && void put(id, { lcd: { backlight: backlight.checked } }),
  }) as HTMLInputElement;
  const brightVal = h('span.dev-val', '255');
  const sendBright = debounced(() => void put(id, { lcd: { brightness: clampInt(+bright.value, 0, 255) } }));
  const bright = h('input', {
    type: 'range', min: 0, max: 255, step: 1,
    'aria-label': 'Jasność podświetlenia',
    oninput: () => ((brightVal.textContent = bright.value), sendBright()),
  }) as HTMLInputElement;

  // Pins
  const pinBody = h('tbody');
  let pinSig = '';
  const addSel = h('select', { 'aria-label': 'Pin do dodania' }) as HTMLSelectElement;
  const addBtn = h('button', {
    type: 'button',
    onclick: () => {
      if (!cur || !addSel.value) return;
      const pins = setPin(cur.state.pins, { pin: +addSel.value, mode: 'off' });
      void put(id, { pins });
    },
  }, 'Dodaj pin');

  const pinRow = (p: Pin): HTMLElement => {
    const modeSel = h(
      'select',
      {
        'aria-label': `Tryb ${pinLabel(p.pin)}`,
        onchange: () => {
          if (!cur) return;
          const prev = cur.state.pins.find((x) => x.pin === p.pin);
          void put(id, { pins: setPin(cur.state.pins, makePin(p.pin, modeSel.value as PinMode, prev)) });
        },
      },
      pinModes(p.pin).map((m) => h('option', { value: m, selected: m === p.mode }, MODE_LABELS[m])),
    ) as HTMLSelectElement;
    const ctl = h('td.dev-ctl');
    const sendPwm = debounced(() => {
      if (cur) void put(id, { pins: setPin(cur.state.pins, { pin: p.pin, mode: 'pwm', value: clampInt(+slider.value, 0, 255) }) });
    });
    const slider = h('input', {
      type: 'range', min: 0, max: 255, step: 1, 'aria-label': `PWM ${pinLabel(p.pin)}`,
      oninput: () => ((sliderVal.textContent = slider.value), sendPwm()),
    }) as HTMLInputElement;
    const sliderVal = h('span.dev-val');
    const toggle = h('input', {
      type: 'checkbox', role: 'switch', 'aria-label': `Stan ${pinLabel(p.pin)}`,
      onchange: () => cur && void put(id, { pins: setPin(cur.state.pins, { pin: p.pin, mode: 'output', value: toggle.checked ? 1 : 0 }) }),
    }) as HTMLInputElement;
    const live = h('span.dev-live');
    if (p.mode === 'output') ctl.append(h('label.dev-switch', toggle, h('span', 'wył / wł')));
    else if (p.mode === 'pwm') ctl.append(slider, sliderVal);
    else if (isInputMode(p.mode)) ctl.append(live);
    else ctl.append(h('span.dev-muted', '–'));
    const tr = h(
      'tr',
      { 'data-pin': p.pin },
      h('td', h('b', pinLabel(p.pin))),
      h('td', modeSel),
      ctl,
      h('td', h('button.dev-x', { type: 'button', 'aria-label': `Usuń ${pinLabel(p.pin)}`, onclick: () => cur && void put(id, { pins: removePin(cur.state.pins, p.pin) }) }, '×')),
    );
    (tr as HTMLElement & { refresh?: (p: Pin, d: DeviceInfo) => void }).refresh = (np, d) => {
      if (document.activeElement !== toggle) toggle.checked = np.value === 1;
      if (document.activeElement !== slider) {
        slider.value = String(np.value ?? 0);
        sliderVal.textContent = slider.value;
      }
      const v = inputValue(d.report, np.pin);
      live.textContent = v === null ? 'brak odczytu' : v ? 'WYSOKI (1)' : 'NISKI (0)';
      live.className = `dev-live${v === null ? '' : v ? ' hi' : ' lo'}`;
    };
    return tr;
  };

  const btn = (label: string, kind: string) =>
    h('button', { type: 'button', onclick: () => void action(id, kind) }, label);

  const el = h(
    'section.card-box.dev-card',
    h('div.dev-head', dot, h('h2', id), status),
    info,
    h(
      'div.dev-sec',
      h('h3', 'Wyświetlacz LCD 16×2'),
      lcd,
      ...inputs.map((x, i) =>
        h('div.dev-line', h('label', { 'aria-label': `Linia ${i + 1}` }, x.input), x.counter),
      ),
      h('div.dev-row', h('button.primary', { type: 'button', onclick: sendLines }, 'Wyślij tekst')),
      h('div.dev-row', h('label.dev-switch', backlight, h('span', 'Podświetlenie'))),
      h('div.dev-row', h('label.dev-slider', h('span', 'Jasność'), bright, brightVal)),
      h(
        'p.dev-hint',
        'Prawdziwe ściemnianie wymaga przełożenia zworki LED na pin PWM. Bez tego podświetlenie działa tylko jako wł./wył.',
      ),
    ),
    h(
      'div.dev-sec',
      h('h3', 'Piny'),
      h('div.dev-tablewrap', h('table.dev-pins', h('thead', h('tr', h('th', 'Pin'), h('th', 'Tryb'), h('th', 'Wartość'), h('th'))), pinBody)),
      h('div.dev-row', addSel, addBtn),
    ),
    h('div.dev-sec', h('h3', 'Akcje'), h('div.dev-row', btn('Mrugnij', 'blink'), btn('Skanuj I2C', 'i2c_scan'), btn('Restart', 'reboot'))),
  );

  const kv = (k: string, v: string) => [h('dt', k), h('dd', v)];

  const update = (d: DeviceInfo): void => {
    cur = d;
    const r = d.report;
    dot.className = `dev-dot${d.online ? ' on' : ''}`;
    dot.title = d.online ? 'online' : 'offline';
    const ok = applyStatus(d) === 'zastosowano';
    status.textContent = `${applyStatus(d)} (rev ${r?.applied_rev ?? '–'} / ${d.state.rev})`;
    status.className = `dev-badge${ok ? ' ok' : ' wait'}`;
    info.replaceChildren(
      ...kv('Stan', d.online ? 'online' : 'offline'),
      ...kv('Ostatnio widziany', fmtAgo(d.last_seen_ms_ago)),
      ...kv('IP', r?.ip ?? '–'),
      ...kv('RSSI', r?.rssi !== undefined ? `${r.rssi} dBm` : '–'),
      ...kv('Uptime', fmtUptime(r?.uptime_s)),
      ...kv('Firmware', r?.fw ?? '–'),
      ...kv('Adres LCD', r?.lcd_addr ?? '–'),
      ...kv('Skan I2C', r?.i2c ? (r.i2c.length ? r.i2c.join(', ') : 'nic nie znaleziono') : '–'),
      ...(r?.msg ? kv('Komunikat', r.msg) : []),
    );

    // LCD: what the server wants the display to show.
    const s = d.state.lcd;
    lcd.className = `dev-lcd${lcdLit(s) ? '' : ' off'}`;
    lcd.style.setProperty('--lit', String(lcdLit(s) ? 0.35 + 0.65 * (s.brightness / 255) : 0));
    lcdRows.forEach((row, i) => (row.textContent = lcdPreview(s.lines[i] ?? '')));
    inputs.forEach((x, i) => {
      if (document.activeElement !== x.input) {
        x.input.value = s.lines[i] ?? '';
        x.counter.textContent = `${Array.from(x.input.value).length}/${LCD_COLS}`;
      }
    });
    if (document.activeElement !== backlight) backlight.checked = s.backlight;
    if (document.activeElement !== bright) {
      bright.value = String(s.brightness);
      brightVal.textContent = bright.value;
    }

    // Pins: rebuild the rows only when the pin list or a mode changed.
    const sig = d.state.pins.map((p) => `${p.pin}:${p.mode}`).join(',');
    if (sig !== pinSig) {
      pinSig = sig;
      pinBody.replaceChildren(...d.state.pins.map(pinRow));
      if (!d.state.pins.length) pinBody.append(h('tr', h('td.dev-muted', { colSpan: 4 }, 'Brak skonfigurowanych pinów.')));
      addSel.replaceChildren(...freePins(d.state.pins).map((p) => h('option', { value: p }, pinLabel(p))));
      addBtn.toggleAttribute('disabled', !addSel.options.length);
    }
    for (const p of d.state.pins) {
      const tr = pinBody.querySelector(`tr[data-pin="${p.pin}"]`) as (HTMLElement & { refresh?: (p: Pin, d: DeviceInfo) => void }) | null;
      tr?.refresh?.(p, d);
    }
  };

  return { el, update };
}
