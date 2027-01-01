import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  armSuppressNextPop,
  clearLastHandledPop,
  clearSuppressNextPop,
  getCommittedHistoryIdx,
  getCurrentHistoryIdx,
  getLastHandledPop,
  isSuppressNextPopArmed,
  readHistoryIdx,
  readHistoryTab,
  setCommittedHistoryIdx,
  setLastHandledPop,
  stampInitialHistoryState,
} from './historyState';

describe('router historyState helpers', () => {
  afterEach(() => {
    clearSuppressNextPop();
    clearLastHandledPop();
    vi.useRealTimers();
    vi.restoreAllMocks();
    window.history.replaceState(null, '', '/');
  });

  it('reads valid numeric historyIdx and rejects invalid values', () => {
    expect(readHistoryIdx({ historyIdx: 0 })).toBe(0);
    expect(readHistoryIdx({ historyIdx: 4 })).toBe(4);
    expect(readHistoryIdx({ historyIdx: Number.NaN })).toBeNull();
    expect(readHistoryIdx({ historyIdx: Number.POSITIVE_INFINITY })).toBeNull();
    expect(readHistoryIdx({ historyIdx: '1' })).toBeNull();
    expect(readHistoryIdx({})).toBeNull();
    expect(readHistoryIdx(null)).toBeNull();
    expect(readHistoryIdx('raw')).toBeNull();
  });

  it('reads valid module tab from history state and rejects unknown values', () => {
    expect(readHistoryTab({ tab: 'tasks' })).toBe('tasks');
    expect(readHistoryTab({ tab: 'dashboard' })).toBe('dashboard');
    expect(readHistoryTab({ tab: 'unknown' })).toBeNull();
    expect(readHistoryTab({ tab: 123 })).toBeNull();
    expect(readHistoryTab({})).toBeNull();
    expect(readHistoryTab(null)).toBeNull();
  });

  it('returns current historyIdx from window.history.state', () => {
    window.history.replaceState({ tab: 'drives', historyIdx: 3 }, '', '/drives');
    expect(getCurrentHistoryIdx()).toBe(3);

    window.history.replaceState(null, '', '/');
    expect(getCurrentHistoryIdx()).toBeNull();
  });

  it('stamps initial history state, preserves existing custom keys, and handles restricted replaceState', () => {
    window.history.replaceState({ customKey: 'keep' }, '', '/accounts');
    stampInitialHistoryState('accounts');
    expect(window.history.state).toEqual({ customKey: 'keep', tab: 'accounts', historyIdx: 0 });
    expect(getCommittedHistoryIdx()).toBe(0);

    window.history.replaceState({ tab: 'tasks', historyIdx: 5 }, '', '/tasks');
    stampInitialHistoryState('tasks');
    expect(getCommittedHistoryIdx()).toBe(5);

    window.history.replaceState(null, '', '/');
    vi.spyOn(window.history, 'replaceState').mockImplementation(() => {
      throw new Error('SecurityError');
    });
    expect(() => stampInitialHistoryState('dashboard')).not.toThrow();
    expect(getCommittedHistoryIdx()).toBe(0);
  });

  it('manages suppressNextPop timer, committedHistoryIdx, and lastHandledPop state', () => {
    vi.useFakeTimers();

    setCommittedHistoryIdx(7);
    expect(getCommittedHistoryIdx()).toBe(7);

    setLastHandledPop({ href: 'http://localhost/tasks', stateIdx: 2 });
    expect(getLastHandledPop()).toEqual({ href: 'http://localhost/tasks', stateIdx: 2 });
    clearLastHandledPop();
    expect(getLastHandledPop()).toBeNull();

    expect(isSuppressNextPopArmed()).toBe(false);
    armSuppressNextPop();
    expect(isSuppressNextPopArmed()).toBe(true);

    vi.advanceTimersByTime(150);
    expect(isSuppressNextPopArmed()).toBe(false);

    armSuppressNextPop();
    expect(isSuppressNextPopArmed()).toBe(true);
    clearSuppressNextPop();
    expect(isSuppressNextPopArmed()).toBe(false);
  });

  it('returns null from getCurrentHistoryIdx when window is undefined (SSR)', () => {
    vi.stubGlobal('window', undefined);
    try {
      expect(getCurrentHistoryIdx()).toBeNull();
      expect(() => stampInitialHistoryState('tasks')).not.toThrow();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('does not spread array-shaped history.state when stamping initial history state', () => {
    window.history.replaceState(['unexpected', 'array'], '', '/logs');
    stampInitialHistoryState('logs');
    expect(window.history.state).toEqual({ tab: 'logs', historyIdx: 0 });
  });

  it('ignores inherited prototype properties, arrays, and non-finite committed history indices', () => {
    const inheritedIdx = Object.create({ historyIdx: 9 });
    expect(readHistoryIdx(inheritedIdx)).toBeNull();
    expect(readHistoryIdx([1, 2])).toBeNull();

    const inheritedTab = Object.create({ tab: 'tasks' });
    expect(readHistoryTab(inheritedTab)).toBeNull();
    expect(readHistoryTab(['tasks'])).toBeNull();

    setCommittedHistoryIdx(4);
    setCommittedHistoryIdx(Number.NaN);
    setCommittedHistoryIdx(Number.POSITIVE_INFINITY);
    expect(getCommittedHistoryIdx()).toBe(4);
  });
});
