// Mission controller page (/mission/controller?code=XXXXX): phone panel for the game master.
// Live state, manual corrections, scene grid, setup form, simulator and a mic area (stub bridge).

import './mission.css';
import { h } from '../dom';
import { LabError, labApi } from '../lab-api';
import {
  adjustMistakes, adjustPool, adjustWires, missionLinks, poolKeys, poolLabel, setupMessages,
  simDeclare, simInquiry, simResolve, trigger,
} from './controller-actions';
import { loadConfig } from './media-config';
import type { MicStatus } from './mic';
import { createMicBridge } from './realtime';
import { MissionSocket } from './net';
import type { MissionClientMsg, MissionServerMsg, MissionState, PendingAction } from './protocol';

const MIC_TEXT: Record<MicStatus, string> = {
  idle: 'Mikrofon wyłączony',
  connecting: 'Łączenie…',
  listening: 'Słucham…',
  paused: 'Wstrzymany',
  error: 'Błąd mikrofonu',
};

export function describePending(p: PendingAction | null): string {
  if (!p) return 'Brak oczekującej akcji.';
  if (p.kind === 'inquiry') return `${p.player} pyta ${p.targetPlayer ?? '?'} o ${p.wireValue ?? '?'}.`;
  const what = { safe_cut: 'bezpieczne cięcie', risky_cut: 'ryzykowne cięcie', equipment: 'wyposażenie' }[p.actionType ?? 'safe_cut'];
  return `${p.player}: ${what}${p.wireValue ? ` (${p.wireValue})` : ''}.`;
}

function btn(label: string, onclick: () => void, cls = ''): HTMLElement {
  return h(`button.mc-btn${cls ? '.' + cls : ''}`, { type: 'button', onclick }, label);
}

class Controller {
  private socket: MissionSocket | null = null;
  private state: MissionState | null = null;
  private summary = '';
  private connected = false;
  private lastResult = '';
  private mic = createMicBridge({ send: (m) => this.socket?.send(m) ?? false });
  private transcript = '';
  private micStatus: MicStatus = 'idle';
  private micDetail = '';
  private scenes: string[] = [];
  private code: string;

  // Static panels (built once so typed input survives state updates).
  private statusEl = h('div.mc-status');
  private liveEl = h('div.mc-live');
  private simEl = h('div.mc-sim');
  private simKey = '';
  private micEl = h('div.mc-mic');
  private sceneEl = h('div.mc-scenes');

  constructor(private root: HTMLElement, code: string) {
    this.code = code;
    this.mic.onStatus((s, d) => {
      this.micStatus = s;
      this.micDetail = d ?? '';
      this.drawMic();
    });
    this.mic.onTranscript((t) => {
      this.transcript = t;
      this.drawMic();
    });
  }

  private send(msg: MissionClientMsg): void {
    if (!this.socket?.send(msg)) this.lastResult = 'Brak połączenia z serwerem.';
    this.drawStatus();
  }

  async start(): Promise<void> {
    this.root.replaceChildren(h('main.mc', h('p.mc-note', 'Ładowanie…')));
    try {
      await labApi.games(); // auth probe
    } catch (e) {
      if (e instanceof LabError && e.status === 401) return this.showLogin();
      if (!(e instanceof LabError && e.status === 404)) return this.showError(e);
    }
    await this.enter();
  }

  private showError(e: unknown): void {
    this.root.replaceChildren(h('main.mc', h('p.mc-err', e instanceof Error ? e.message : String(e))));
  }

  private showLogin(msg = ''): void {
    const pw = h('input', { type: 'password', placeholder: 'Hasło laboratorium', autocomplete: 'current-password' }) as HTMLInputElement;
    const form = h(
      'form.mc-card',
      {
        onsubmit: async (e: Event) => {
          e.preventDefault();
          try {
            await labApi.login(pw.value);
            await this.start();
          } catch {
            this.showLogin('Nieprawidłowe hasło.');
          }
        },
      },
      h('h2', 'Logowanie'),
      msg && h('p.mc-err', msg),
      pw,
      h('button.primary', { type: 'submit' }, 'Zaloguj'),
    );
    this.root.replaceChildren(h('main.mc', form));
  }

  private async enter(): Promise<void> {
    if (!this.code) {
      try {
        const res = await fetch('/api/mission/sessions', { method: 'POST', credentials: 'same-origin' });
        if (res.status === 401) return this.showLogin();
        if (!res.ok) throw new Error(`Nie udało się utworzyć sesji (HTTP ${res.status}).`);
        this.code = ((await res.json()) as { code: string }).code;
        history.replaceState(null, '', `/mission/controller?code=${encodeURIComponent(this.code)}`);
      } catch (e) {
        return this.showError(e);
      }
    }
    this.scenes = Object.keys(await loadConfig());
    this.build();
    this.socket = new MissionSocket(this.code, 'controller', {
      onMessage: (m) => this.onMessage(m),
      onStatus: (c) => {
        this.connected = c;
        this.drawStatus();
      },
    });
    this.socket.open();
  }

  private onMessage(m: MissionServerMsg): void {
    this.mic.handleServerMessage(m);
    if (m.type === 'state') {
      this.state = m.state;
      this.summary = m.summary;
      this.drawLive();
      this.drawSim();
    } else if (m.type === 'tool_result') {
      this.lastResult = `${m.output.ok ? '✓' : '✗'} ${m.output.message}`;
      this.summary = m.summary;
      this.drawStatus();
    } else if (m.type === 'error') {
      this.lastResult = `✗ ${m.message}`;
      this.drawStatus();
    }
  }

  // ---- Layout ----

  private build(): void {
    const links = missionLinks(location.origin, this.code);
    const head = h(
      'section.mc-card',
      h('h1', 'Misja – sterownik'),
      h('p', 'Kod: ', h('b.mc-code', this.code)),
      h('p', h('a', { href: links.tv, target: '_blank', rel: 'noopener' }, 'Otwórz widok TV'), ' · ', btn('Kopiuj link TV', () => void navigator.clipboard?.writeText(links.tv))),
      this.statusEl,
    );
    this.sceneEl.replaceChildren(...this.scenes.map((k) => btn(k, () => this.send(trigger(k)), 'scene')));
    this.root.replaceChildren(
      h(
        'main.mc',
        head,
        h('section.mc-card', h('h2', 'Mikrofon'), this.micEl),
        this.liveEl,
        h('section.mc-card', h('h2', 'Sceny'), this.sceneEl),
        this.setupCard(),
        h('section.mc-card', h('h2', 'Symulator'), this.simEl),
      ),
    );
    this.drawStatus();
    this.drawMic();
    this.drawLive();
    this.drawSim();
  }

  private drawStatus(): void {
    this.statusEl.replaceChildren(
      h('p', { class: this.connected ? 'mc-ok' : 'mc-err' }, this.connected ? 'Połączono' : 'Rozłączono – łączenie…'),
      this.lastResult && h('p.mc-note', this.lastResult),
    );
  }

  private drawMic(): void {
    const st = this.micStatus;
    const buttons =
      st === 'listening'
        ? [btn('Pauza', () => this.mic.pause(), 'primary'), btn('Stop', () => this.mic.stop())]
        : st === 'paused'
          ? [btn('Wznów', () => this.mic.resume(), 'primary'), btn('Stop', () => this.mic.stop())]
          : st === 'connecting'
            ? [btn('Stop', () => this.mic.stop())]
            : [btn('Start', () => void this.mic.start(), 'primary')];
    this.micEl.replaceChildren(
      ...buttons,
      h('p.mc-note', MIC_TEXT[st], this.micDetail && ` – ${this.micDetail}`),
      this.transcript && h('p.mc-note', `„${this.transcript}”`),
    );
  }

  private drawLive(): void {
    const s = this.state;
    if (!s) {
      this.liveEl.replaceChildren(h('section.mc-card', h('p.mc-note', 'Czekam na stan misji…')));
      return;
    }
    const players = s.players.length
      ? s.players.map((p) =>
          h(
            '.mc-row',
            h('span.mc-name', p.name),
            h('span.mc-val', `${p.wiresLeft} kabli`),
            btn('−', () => this.send(adjustWires(p.name, -1)), 'step'),
            btn('+', () => this.send(adjustWires(p.name, 1)), 'step'),
          ),
        )
      : [h('p.mc-note', 'Brak graczy – zarejestruj ich poniżej.')];
    const pool = poolKeys(s.pool).map((k) =>
      h(
        '.mc-pool',
        h('span.mc-name', poolLabel(k)),
        btn('−', () => this.send(adjustPool(k, -1)), 'step'),
        h('b', String(s.pool[k])),
        btn('+', () => this.send(adjustPool(k, 1)), 'step'),
      ),
    );
    this.liveEl.replaceChildren(
      h(
        'section.mc-card',
        h('h2', `Tura ${s.turn} · ${s.phase}`),
        h('p.mc-note', this.summary),
        h('h3', 'Gracze'),
        ...players,
        h('h3', 'Pula'),
        h('.mc-poolgrid', pool),
        h(
          '.mc-row',
          h('span.mc-name', 'Pomyłki'),
          h('span.mc-val', `${s.mistakes}/${s.mistakesLimit}`),
          btn('−', () => this.send(adjustMistakes(-1)), 'step'),
          btn('+', () => this.send(adjustMistakes(1)), 'step'),
        ),
        h('h3', 'Oczekuje'),
        h('p', describePending(s.pendingAction)),
        h('h3', 'Dziennik'),
        h('ul.mc-log', s.log.slice(-6).map((l) => h('li', l))),
      ),
    );
  }

  private setupCard(): HTMLElement {
    const names = h('textarea', { rows: 4, placeholder: 'Imiona graczy, jedno w linii' }) as HTMLTextAreaElement;
    const notes = h('textarea', { rows: 4, placeholder: 'Opis głosu, linia po linii (opcjonalnie)' }) as HTMLTextAreaElement;
    const wires = h('input', { type: 'number', value: '10', min: '1', max: '30', inputmode: 'numeric' }) as HTMLInputElement;
    const limit = h('input', { type: 'number', value: '4', min: '1', max: '20', inputmode: 'numeric' }) as HTMLInputElement;
    return h(
      'form.mc-card',
      {
        onsubmit: (e: Event) => {
          e.preventDefault();
          for (const m of setupMessages({ names: names.value, notes: notes.value, wiresPerPlayer: Number(wires.value), mistakesLimit: Number(limit.value) })) this.send(m);
        },
      },
      h('h2', 'Ustawienia misji'),
      h('label.field', h('span', 'Gracze'), names),
      h('label.field', h('span', 'Głosy'), notes),
      h('label.field', h('span', 'Kable na gracza'), wires),
      h('label.field', h('span', 'Limit pomyłek'), limit),
      h('button.primary', { type: 'submit' }, 'Zarejestruj graczy i zacznij'),
    );
  }

  private drawSim(): void {
    const names = this.state?.players.map((p) => p.name) ?? [];
    const pool = this.state ? poolKeys(this.state.pool) : [];
    const key = names.join('|') + '#' + pool.join('|');
    if (key === this.simKey) return; // keep selections while state ticks
    this.simKey = key;
    const sel = (opts: string[], labels?: (o: string) => string) =>
      h('select', opts.map((o) => h('option', { value: o }, labels ? labels(o) : o))) as HTMLSelectElement;
    const asker = sel(names);
    const target = sel(names);
    if (names.length > 1) target.selectedIndex = 1;
    const value = sel(pool, poolLabel);
    const inquiry = h('.mc-simrow', asker, h('span', '→'), target, h('span', 'o'), value);
    const risky = sel(pool, poolLabel);
    if (!names.length) {
      this.simEl.replaceChildren(h('p.mc-note', 'Najpierw zarejestruj graczy.'));
      return;
    }
    this.simEl.replaceChildren(
      h('h3', 'Pytanie'),
      inquiry,
      btn('Zapytaj', () => this.send(simInquiry(asker.value, target.value, value.value))),
      h('h3', 'Wynik tury'),
      h('.mc-simrow', btn('Sukces', () => this.send(simResolve(true)), 'ok'), btn('Porażka', () => this.send(simResolve(false)), 'bad')),
      h('h3', 'Deklaracje'),
      h('.mc-simrow', risky),
      h(
        '.mc-simrow',
        btn('Ryzykowne cięcie', () => this.send(simDeclare(asker.value, 'risky_cut', risky.value))),
        btn('Wyposażenie', () => this.send(simDeclare(asker.value, 'equipment'))),
        btn('Bezpieczne cięcie', () => this.send(simDeclare(asker.value, 'safe_cut', risky.value))),
      ),
      h('p.mc-note', 'Deklarujący: gracz z pola „pytający” powyżej.'),
    );
  }
}

export function renderController(root: HTMLElement): void {
  const code = new URLSearchParams(location.search).get('code')?.trim().toUpperCase() ?? '';
  void new Controller(root, code).start();
}
