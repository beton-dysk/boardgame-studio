// Typed client of the lab REST API (docs/lab-api.md). Texts for people are Polish, ids English.
// Game seeds are u64: integers of 16+ digits under a "seed" key are kept as strings (see parseLabJson).

export type OutcomeKind = 'competitive' | 'coop';
export interface Choice { id: string; label: string }
interface OptionBase { id: string; label: string; description: string }
export type OptionField =
  | (OptionBase & { type: 'enum'; choices: Choice[]; default: string })
  | (OptionBase & { type: 'int'; min: number; max: number; default: number })
  | (OptionBase & { type: 'bool'; default: boolean })
  | (OptionBase & { type: 'multi'; choices: Choice[]; default: string[] });
export type OptionValue = string | number | boolean | string[];
export interface LabProfile { id: string; label: string; description: string }
export interface LabMetric { id: string; label: string; unit: string; higher_is_better: boolean }
export interface LabGame {
  game: string;
  outcome: OutcomeKind;
  players: { min: number; max: number };
  options: OptionField[];
  profiles: LabProfile[];
  metrics: LabMetric[];
}
export interface LabLimits { max_games: number; max_runs: number; max_queue: number; threads: number }
export interface GamesResponse { games: LabGame[]; limits: LabLimits; build_id: string }

export interface Scenario {
  game: string;
  players: number;
  options: Record<string, OptionValue>;
  profiles: string[];
  seat_rotation: boolean;
  games: number;
  seed: number;
}

export type RunStatus = 'queued' | 'running' | 'done' | 'cancelled' | 'failed';
export interface RunInfo {
  id: string;
  status: RunStatus;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
  build_id: string;
  scenario: Scenario;
  total: number;
  done: number;
  error: string | null;
}

export type Significance = 'above' | 'below' | 'none';
export interface RateStat {
  successes: number; n: number; rate: number; ci_low: number; ci_high: number;
  baseline: number | null; significant: boolean; significance: Significance;
}
export interface MeanStat { n: number; mean: number; sd: number; ci_half: number }
export interface ProfileStats {
  profile: string; label: string; win: RateStat | null; score: MeanStat; metrics: Record<string, number>;
}
export interface SeatStats { seat: number; win: RateStat | null; score: MeanStat }
export interface Histogram { min: number; bin_width: number; counts: number[] }
export interface LengthStats { mean: number; min: number; max: number; median: number }
export interface Summary {
  game: string; outcome: OutcomeKind; games: number; completed: number; errors: number;
  step_limits: number; players: number; profiles: ProfileStats[]; seats: SeatStats[];
  score_histogram: Histogram | null; length: LengthStats | null; tie_rate: number | null;
  coop: { win: RateStat; loss_causes: Record<string, number> } | null;
  verdicts: string[];
}
export interface RunDetail extends RunInfo { summary: Summary | null }

export interface Interesting { kind: 'closest' | 'blowout' | 'error'; note: string }
export interface TraceStep { seats: number[]; actions: unknown[]; text: string | null }
export interface GameRecord {
  seed: string;
  index: number;
  profiles: string[];
  scores: number[];
  metrics: Record<string, number>[];
  winners: number[];
  outcome: string | null;
  steps: number;
  error: string | null;
  step_limit: boolean;
  margin: number | null;
  interesting: Interesting | null;
  trace?: { steps: TraceStep[] } | null;
  /** Replay frames (wire-coop logs only), see wire-replay.ts. */
  frames?: unknown;
}
export interface GamesList { run_id: string; total: number; offset: number; limit: number; games: GameRecord[] }
export interface GamesQuery {
  sort?: string; order?: string; outcome?: string; status?: string; profile?: string; winner?: number; offset?: number; limit?: number;
}
export interface GameLog {
  run_id: string; seed: string; index: number; build_id: string; run_build_id: string;
  matches_stored: boolean; warning: string | null; record: GameRecord;
}
export interface DeltaStat { n: number; a: number; b: number; delta: number; ci_half: number; significant: boolean }
export interface ProfileDelta { profile: string; label: string; win: DeltaStat | null; score: DeltaStat }
export interface Comparison {
  paired_games: number; skipped: number; profiles: ProfileDelta[]; team: DeltaStat | null; verdicts: string[];
}
export interface CompareResponse { a: RunInfo; b: RunInfo; comparison: Comparison; warnings: string[] }

/** Parses a lab response; u64 seeds (16+ digits after a "seed" key) become strings so no precision is lost. */
export function parseLabJson(text: string): unknown {
  return JSON.parse(text.replace(/("seed"\s*:\s*)(\d{16,})/g, '$1"$2"'));
}

export interface LandingInspection {
  tracks: string[]; track: string | null; airport: number | null; rounds: number | null;
  unsupported: string[]; error: string | null;
}

export class LabError extends Error {
  constructor(public status: number, public code: string, message: string) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`/api/lab${path}`, {
    method,
    credentials: 'same-origin',
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let json: unknown = null;
  try {
    json = text ? parseLabJson(text) : null;
  } catch {
    /* non-JSON body */
  }
  if (!res.ok) {
    const e = (json ?? {}) as { code?: string; message?: string };
    throw new LabError(res.status, e.code ?? 'error', e.message ?? `HTTP ${res.status}`);
  }
  return json as T;
}

export const labApi = {
  login: (password: string) => call<{ ok: boolean }>('POST', '/login', { password }),
  logout: () => call<{ ok: boolean }>('POST', '/logout'),
  games: () => call<GamesResponse>('GET', '/games'),
  runs: () => call<{ runs: RunInfo[] }>('GET', '/runs').then((r) => r.runs),
  startRun: (s: Scenario) => call<RunInfo>('POST', '/runs', s),
  run: (id: string) => call<RunDetail>('GET', `/runs/${encodeURIComponent(id)}`),
  remove: (id: string) => call<null>('DELETE', `/runs/${encodeURIComponent(id)}`),
  runGames: (id: string, q: GamesQuery = {}) => {
    const p = new URLSearchParams();
    for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== '') p.set(k, String(v));
    return call<GamesList>('GET', `/runs/${encodeURIComponent(id)}/games?${p}`);
  },
  log: (id: string, seed: string) => call<GameLog>('GET', `/runs/${encodeURIComponent(id)}/games/${encodeURIComponent(seed)}/log`),
  inspectLanding: (link: string, track?: string) => call<LandingInspection>('POST', '/crew-landing/inspect', { link, track }),
  compare: (a: string, b: string) => call<CompareResponse>('GET', `/compare?a=${encodeURIComponent(a)}&b=${encodeURIComponent(b)}`),
  cancel: (id: string) => call<RunInfo>('POST', `/runs/${encodeURIComponent(id)}/cancel`),
};
