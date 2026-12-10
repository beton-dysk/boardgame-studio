// Central media config of the mission TV. Files live under /media/mission/ (not committed).
// An optional /media/mission/config.json merges over these defaults per event key.

export interface MediaEntry {
  /** Video file URL (mp4). */
  video?: string;
  /** Separate audio track URL (mp3). */
  audio?: string;
  /** `interrupt` cuts the current reaction, `queue` waits for it. */
  priority: 'interrupt' | 'queue';
  /** Polish line spoken by the narrator; shown as caption (and in the placeholder). */
  caption: string;
  /** Loop the video (idle). */
  loop?: boolean;
}

export type MediaConfig = Record<string, MediaEntry>;

export const MEDIA_BASE = '/media/mission/';
export const IDLE_KEY = 'idle';

const clip = (key: string, priority: MediaEntry['priority'], caption: string): MediaEntry => ({
  video: `${MEDIA_BASE}${key}.mp4`,
  audio: `${MEDIA_BASE}${key}.mp3`,
  priority,
  caption,
});

export const DEFAULT_CONFIG: MediaConfig = {
  idle: { video: `${MEDIA_BASE}idle.mp4`, priority: 'queue', caption: 'Czekamy na ruch…', loop: true },
  intro: clip('intro', 'interrupt', 'Zaczynamy misję. Powodzenia!'),
  mistake: clip('mistake', 'interrupt', 'Pomyłka! Bomba tyka coraz głośniej.'),
  success: clip('success', 'queue', 'Dobrze! Kabel przecięty.'),
  risky_cut: clip('risky_cut', 'queue', 'Ryzykowne cięcie… wstrzymajcie oddech.'),
  equipment_used: clip('equipment_used', 'queue', 'Użyto wyposażenia.'),
  low_wires_warning: clip('low_wires_warning', 'queue', 'Zostało już tylko kilka kabli!'),
  victory: clip('victory', 'interrupt', 'Bomba rozbrojona! Wygraliście!'),
  defeat: clip('defeat', 'interrupt', 'Bum! Misja nieudana.'),
};

/** Fallback for custom event keys without config. */
export function fallbackEntry(key: string): MediaEntry {
  return { priority: 'queue', caption: key };
}

function isObj(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

/** Merge a runtime override over a base config, field by field. Invalid fields are ignored. */
export function mergeConfig(base: MediaConfig, override: unknown): MediaConfig {
  const out: MediaConfig = {};
  for (const [k, v] of Object.entries(base)) out[k] = { ...v };
  if (!isObj(override)) return out;
  for (const [key, raw] of Object.entries(override)) {
    if (!isObj(raw)) continue;
    const next: MediaEntry = { ...(out[key] ?? fallbackEntry(key)) };
    if (typeof raw.video === 'string') next.video = raw.video;
    if (typeof raw.audio === 'string') next.audio = raw.audio;
    if (raw.priority === 'interrupt' || raw.priority === 'queue') next.priority = raw.priority;
    if (typeof raw.caption === 'string') next.caption = raw.caption;
    if (typeof raw.loop === 'boolean') next.loop = raw.loop;
    out[key] = next;
  }
  return out;
}

export async function loadConfig(): Promise<MediaConfig> {
  try {
    const res = await fetch(`${MEDIA_BASE}config.json`, { cache: 'no-cache' });
    const type = res.headers.get('content-type') ?? '';
    if (!res.ok || !type.includes('json')) return mergeConfig(DEFAULT_CONFIG, null);
    return mergeConfig(DEFAULT_CONFIG, await res.json());
  } catch {
    return mergeConfig(DEFAULT_CONFIG, null);
  }
}
