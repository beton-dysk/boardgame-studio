import { describe, expect, it } from 'vitest';
import { DEFAULT_CONFIG, mergeConfig } from './media-config';
import { enqueue, finish, initialPlayer, placeholderMs, type Reaction } from './player';

const r = (key: string, priority: 'interrupt' | 'queue'): Reaction => ({ key, entry: { priority, caption: key } });

describe('player', () => {
  it('starts immediately when idle', () => {
    const { state, action } = enqueue(initialPlayer(), r('success', 'queue'));
    expect(action).toEqual({ type: 'start', reaction: r('success', 'queue') });
    expect(state.current?.key).toBe('success');
  });

  it('queues behind a running reaction', () => {
    let s = enqueue(initialPlayer(), r('success', 'queue')).state;
    const res = enqueue(s, r('risky_cut', 'queue'));
    expect(res.action.type).toBe('none');
    s = res.state;
    expect(s.queue.map((q) => q.key)).toEqual(['risky_cut']);
    const f = finish(s);
    expect(f.action).toEqual({ type: 'start', reaction: r('risky_cut', 'queue') });
    expect(finish(f.state).action).toEqual({ type: 'idle' });
  });

  it('interrupt replaces current and drops the queue', () => {
    let s = enqueue(initialPlayer(), r('success', 'queue')).state;
    s = enqueue(s, r('risky_cut', 'queue')).state;
    const res = enqueue(s, r('defeat', 'interrupt'));
    expect(res.action).toEqual({ type: 'start', reaction: r('defeat', 'interrupt') });
    expect(res.state.queue).toEqual([]);
    expect(finish(res.state).action).toEqual({ type: 'idle' });
  });

  it('finish while idle does nothing', () => {
    expect(finish(initialPlayer()).action.type).toBe('none');
  });

  it('placeholder lasts at least 3 s and grows with caption', () => {
    expect(placeholderMs('a')).toBe(3000);
    expect(placeholderMs('x'.repeat(100))).toBeGreaterThan(3000);
    expect(placeholderMs('x'.repeat(1000))).toBe(8000);
  });
});

describe('mergeConfig', () => {
  it('keeps defaults without override', () => {
    expect(mergeConfig(DEFAULT_CONFIG, null)).toEqual(DEFAULT_CONFIG);
  });

  it('overrides fields and adds custom keys', () => {
    const m = mergeConfig(DEFAULT_CONFIG, {
      mistake: { video: '/media/mission/x.mp4', priority: 'queue' },
      party: { caption: 'Impreza!', video: '/media/mission/party.mp4' },
      bad: 5,
    });
    expect(m.mistake.video).toBe('/media/mission/x.mp4');
    expect(m.mistake.priority).toBe('queue');
    expect(m.mistake.caption).toBe(DEFAULT_CONFIG.mistake.caption);
    expect(m.party.caption).toBe('Impreza!');
    expect(m.bad).toBeUndefined();
    expect(DEFAULT_CONFIG.mistake.priority).toBe('interrupt');
  });
});
