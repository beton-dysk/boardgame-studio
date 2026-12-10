// Mission TV page (/mission/tv?code=XXXXX): plays reaction clips on two crossfading video buffers.
// Missing files fall back to a styled placeholder, so everything works before real media exist.

import './mission.css';
import { h } from '../dom';
import { DEFAULT_CONFIG, fallbackEntry, IDLE_KEY, loadConfig, type MediaConfig, type MediaEntry } from './media-config';
import { MissionSocket } from './net';
import { enqueue, finish, initialPlayer, placeholderMs, type Action, type PlayerState, type Reaction } from './player';
import type { MissionServerMsg } from './protocol';

/** True when the URL answers with a media file (not 404 and not the SPA's index.html). */
async function probe(url: string | undefined, kind: 'video' | 'audio'): Promise<boolean> {
  if (!url) return false;
  try {
    const res = await fetch(url, { method: 'HEAD' });
    const type = res.headers.get('content-type') ?? '';
    return res.ok && (type.startsWith(`${kind}/`) || type === 'application/octet-stream');
  } catch {
    return false;
  }
}

function makeVideo(): HTMLVideoElement {
  const v = h('video.mv') as HTMLVideoElement;
  v.playsInline = true;
  v.preload = 'auto';
  v.muted = true;
  return v;
}

class Tv {
  private config: MediaConfig = DEFAULT_CONFIG;
  private player: PlayerState = initialPlayer();
  private buffers = [makeVideo(), makeVideo()];
  private front = 0;
  private audio = h('audio') as HTMLAudioElement;
  private gen = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private started = false;
  private caption = h('div.m-caption');
  private videoCaption = h('div.m-caption.m-vcaption');
  private eventName = h('div.m-event');
  private placeholder = h('div.m-placeholder', h('div.m-pulse'), this.eventName, this.caption);
  private status = h('div.m-status');
  private overlay: HTMLElement;
  private socket: MissionSocket | null = null;

  constructor(
    private readonly root: HTMLElement,
    private readonly code: string | null,
  ) {
    this.overlay = h(
      'button.m-overlay',
      { type: 'button', onclick: () => this.unlock() },
      h('div.m-overlay-title', 'Kliknij, aby rozpocząć'),
      h('div.m-overlay-sub', this.code ? `Sesja ${this.code}` : 'Brak kodu sesji w adresie (?code=…)'),
    );
    this.buffers[0].classList.add('front');
    this.root.replaceChildren(
      h('main.mission-tv', ...this.buffers, this.placeholder, this.videoCaption, this.status, this.overlay),
    );
    this.audio.preload = 'auto';
    document.body.append(this.audio);
  }

  async start(): Promise<void> {
    this.showPlaceholder(IDLE_KEY, this.entry(IDLE_KEY).caption);
    this.config = await loadConfig();
    this.showIdle();
    if (!this.code) return;
    this.socket = new MissionSocket(this.code, 'tv', {
      onMessage: (m) => this.onMessage(m),
      onStatus: (ok) => {
        this.status.textContent = ok ? '' : 'Łączenie…';
      },
    });
    this.socket.open();
  }

  private entry(key: string): MediaEntry {
    return this.config[key] ?? fallbackEntry(key);
  }

  private onMessage(m: MissionServerMsg): void {
    if (m.type !== 'play') return;
    const reaction: Reaction = { key: m.event, entry: this.entry(m.event) };
    const res = enqueue(this.player, reaction);
    this.player = res.state;
    this.run(res.action);
  }

  private run(a: Action): void {
    if (a.type === 'start') void this.play(a.reaction);
    else if (a.type === 'idle') this.showIdle();
  }

  private next(): void {
    const res = finish(this.player);
    this.player = res.state;
    this.run(res.action);
  }

  private clearTimer(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  private showPlaceholder(key: string, caption: string): void {
    this.eventName.textContent = key === IDLE_KEY ? '' : key.replaceAll('_', ' ');
    this.caption.textContent = caption;
    this.placeholder.classList.add('on');
    this.videoCaption.classList.remove('on');
  }

  private showCaptionOverVideo(caption: string): void {
    this.placeholder.classList.remove('on');
    this.videoCaption.textContent = caption;
    this.videoCaption.classList.toggle('on', caption !== '');
  }

  private stopAudio(): void {
    this.audio.pause();
    this.audio.onended = null;
  }

  private showIdle(): void {
    void this.play({ key: IDLE_KEY, entry: this.entry(IDLE_KEY) }, true);
  }

  /** Show a reaction (or the idle loop). Stale async work is dropped through the generation counter. */
  private async play(reaction: Reaction, idle = false): Promise<void> {
    const gen = ++this.gen;
    this.clearTimer();
    this.stopAudio();
    const { entry, key } = reaction;
    const [hasVideo, hasAudio] = await Promise.all([probe(entry.video, 'video'), probe(entry.audio, 'audio')]);
    if (gen !== this.gen) return;

    // The reaction ends when its audio and its visual part (video or placeholder timer) are done.
    const open = { audio: hasAudio && this.started, visual: true };
    const settle = (part: 'audio' | 'visual'): void => {
      open[part] = false;
      if (!idle && gen === this.gen && !open.audio && !open.visual) this.next();
    };

    if (open.audio) {
      this.audio.src = entry.audio!;
      this.audio.onended = () => settle('audio');
      this.audio.play().catch(() => settle('audio'));
    }

    const fallback = (): void => {
      if (gen !== this.gen) return;
      this.showPlaceholder(key, entry.caption);
      if (!idle) {
        this.clearTimer();
        this.timer = setTimeout(() => settle('visual'), placeholderMs(entry.caption));
      }
    };

    if (!hasVideo) {
      fallback();
      return;
    }
    const hidden = this.buffers[1 - this.front];
    hidden.loop = !!entry.loop;
    hidden.muted = hasAudio || !this.started;
    hidden.src = entry.video!;
    hidden.onplaying = () => {
      if (gen !== this.gen) return;
      hidden.onplaying = null;
      this.swap();
      this.showCaptionOverVideo(idle ? '' : entry.caption);
    };
    hidden.onerror = fallback;
    hidden.onended = () => settle('visual');
    hidden.play().catch(fallback);
  }

  private swap(): void {
    const old = this.buffers[this.front];
    this.front = 1 - this.front;
    this.buffers[this.front].classList.add('front');
    old.classList.remove('front');
    // Stop the old buffer once the crossfade (~150 ms) is over.
    setTimeout(() => {
      if (old !== this.buffers[this.front]) {
        old.pause();
        old.removeAttribute('src');
        old.load();
      }
    }, 250);
  }

  private unlock(): void {
    this.started = true;
    this.overlay.remove();
    document.documentElement.requestFullscreen?.().catch(() => undefined);
    // Re-run the current scene so audio and sound are enabled.
    const cur = this.player.current;
    if (cur) void this.play(cur);
    else this.showIdle();
  }
}

export function renderTv(root: HTMLElement): void {
  const code = new URLSearchParams(location.search).get('code')?.trim().toUpperCase() || null;
  void new Tv(root, code).start();
}
