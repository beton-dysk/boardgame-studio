// Pure scheduling logic of the TV: queue vs interrupt, return to idle. No DOM, no timers.

import type { MediaEntry } from './media-config';

export interface Reaction {
  key: string;
  entry: MediaEntry;
}

export interface PlayerState {
  /** The reaction on screen, or null when idle. */
  current: Reaction | null;
  queue: Reaction[];
}

export type Action = { type: 'start'; reaction: Reaction } | { type: 'idle' } | { type: 'none' };

export const initialPlayer = (): PlayerState => ({ current: null, queue: [] });

/** An event arrived. Interrupt cuts the current reaction (and clears the queue), queue waits. */
export function enqueue(s: PlayerState, reaction: Reaction): { state: PlayerState; action: Action } {
  if (reaction.entry.priority === 'interrupt' || !s.current) {
    return { state: { current: reaction, queue: [] }, action: { type: 'start', reaction } };
  }
  return { state: { current: s.current, queue: [...s.queue, reaction] }, action: { type: 'none' } };
}

/** The current reaction finished (video ended or placeholder timed out): next in queue, or idle. */
export function finish(s: PlayerState): { state: PlayerState; action: Action } {
  if (!s.current) return { state: s, action: { type: 'none' } };
  const [next, ...rest] = s.queue;
  if (next) return { state: { current: next, queue: rest }, action: { type: 'start', reaction: next } };
  return { state: { current: null, queue: [] }, action: { type: 'idle' } };
}

/** How long a placeholder reaction stays: ~3 s, longer for long captions. */
export function placeholderMs(caption: string): number {
  return Math.min(8000, Math.max(3000, caption.length * 70));
}
