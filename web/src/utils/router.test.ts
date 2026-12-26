import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MODULE_TABS,
  commitHistoryNavigation,
  getHashForTab,
  getInitialTab,
  getPathForTab,
  isModuleTabKey,
  navigateToTab,
  parseTabFromLocation,
  rollbackHistoryNavigation,
  shouldUseHashRouting,
  subscribeToNavigation,
} from './router';

describe('router helpers', () => {
  beforeEach(() => {
    window.history.replaceState(null, '', '/');
    getInitialTab();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    window.history.replaceState(null, '', '/');
  });

  it('validates module tab keys and formats paths and hashes', () => {
    for (const tab of MODULE_TABS) {
      expect(isModuleTabKey(tab)).toBe(true);
    }
    expect(isModuleTabKey('unknown')).toBe(false);
    expect(isModuleTabKey('')).toBe(false);

    expect(getPathForTab('dashboard')).toBe('/');
    expect(getPathForTab('tasks')).toBe('/tasks');
    expect(getPathForTab('workflows')).toBe('/workflows');

    expect(getHashForTab('dashboard')).toBe('#/');
    expect(getHashForTab('tasks')).toBe('#/tasks');
    expect(getHashForTab('logs')).toBe('#/logs');
  });

  it('decides hash routing for file protocol, hash URLs, and unknown or nested pathnames', () => {
    expect(shouldUseHashRouting({ protocol: 'file:', pathname: '/', hash: '' })).toBe(true);
    expect(shouldUseHashRouting({ protocol: 'http:', pathname: '/', hash: '#/tasks' })).toBe(true);
    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '/sub/app', hash: '' })).toBe(true);
    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '/unknown', hash: '' })).toBe(true);

    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '/', hash: '' })).toBe(false);
    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '', hash: '' })).toBe(false);
    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '/tasks/', hash: '' })).toBe(false);
    expect(shouldUseHashRouting({ protocol: 'https:', pathname: '/DRIVES', hash: '' })).toBe(false);
  });

  it('parses tab from hash with precedence over pathname and falls back to dashboard', () => {
    expect(parseTabFromLocation({ pathname: '/drives', hash: '#/tasks' })).toBe('tasks');
    expect(parseTabFromLocation({ pathname: '/drives', hash: '#/WORKFLOWS/extra' })).toBe(
      'workflows'
    );
    expect(parseTabFromLocation({ pathname: '/drives', hash: '#/' })).toBe('dashboard');
    expect(parseTabFromLocation({ pathname: '/drives', hash: '#/invalid' })).toBe('dashboard');

    expect(parseTabFromLocation({ pathname: '/', hash: '' })).toBe('dashboard');
    expect(parseTabFromLocation({ pathname: '/accounts/', hash: '' })).toBe('accounts');
    expect(parseTabFromLocation({ pathname: '/FILES/nested', hash: '' })).toBe('files');
    expect(parseTabFromLocation({ pathname: '/nonexistent', hash: '' })).toBe('dashboard');
  });

  it('reads initial tab from window.location and stamps historyIdx when absent', () => {
    window.history.replaceState(null, '', '/settings');
    expect(getInitialTab()).toBe('settings');
    expect(window.history.state).toEqual({ tab: 'settings', historyIdx: 0 });

    window.history.replaceState(null, '', '/#/logs');
    expect(getInitialTab()).toBe('logs');
    expect(window.history.state).toEqual({ tab: 'logs', historyIdx: 0 });
  });

  it('navigates using pathname pushState/replaceState with monotonic historyIdx and skips redundant updates', () => {
    const pushSpy = vi.spyOn(window.history, 'pushState');
    const replaceSpy = vi.spyOn(window.history, 'replaceState');

    navigateToTab('dashboard');
    expect(pushSpy).not.toHaveBeenCalled();
    expect(replaceSpy).not.toHaveBeenCalled();

    navigateToTab('tasks');
    expect(pushSpy).toHaveBeenCalledTimes(1);
    expect(pushSpy).toHaveBeenLastCalledWith({ tab: 'tasks', historyIdx: 1 }, '', '/tasks');
    expect(window.location.pathname).toBe('/tasks');

    navigateToTab('tasks');
    expect(pushSpy).toHaveBeenCalledTimes(1);

    navigateToTab('drives', { replace: true });
    expect(replaceSpy).toHaveBeenCalledTimes(1);
    expect(replaceSpy).toHaveBeenLastCalledWith({ tab: 'drives', historyIdx: 1 }, '', '/drives');
    expect(window.location.pathname).toBe('/drives');
  });

  it('navigates using hash mode when hash routing is active and preserves query string', () => {
    window.history.replaceState(null, '', '/custom-prefix/?foo=1#/tasks');
    getInitialTab();
    const pushSpy = vi.spyOn(window.history, 'pushState');
    const replaceSpy = vi.spyOn(window.history, 'replaceState');

    navigateToTab('tasks');
    expect(pushSpy).not.toHaveBeenCalled();

    navigateToTab('notify');
    expect(pushSpy).toHaveBeenCalledWith(
      { tab: 'notify', historyIdx: 1 },
      '',
      '/custom-prefix/?foo=1#/notify'
    );
    expect(window.location.hash).toBe('#/notify');

    navigateToTab('dashboard', { replace: true });
    expect(replaceSpy).toHaveBeenCalledWith(
      { tab: 'dashboard', historyIdx: 1 },
      '',
      '/custom-prefix/?foo=1#/'
    );
    expect(window.location.hash).toBe('#/');
  });

  it('falls back to window.location.hash when history API throws', () => {
    vi.spyOn(window.history, 'pushState').mockImplementation(() => {
      throw new Error('SecurityError');
    });

    navigateToTab('storage');
    expect(window.location.hash).toBe('#/storage');

    navigateToTab('emby');
    expect(window.location.hash).toBe('#/emby');
  });

  it('subscribes to popstate and hashchange events and cleans up listeners', () => {
    const onTabChange = vi.fn();
    const unsubscribe = subscribeToNavigation(onTabChange);
    try {
      window.history.replaceState(null, '', '/records');
      window.dispatchEvent(new PopStateEvent('popstate'));
      expect(onTabChange).toHaveBeenLastCalledWith('records');

      window.history.replaceState(null, '', '/#/workflows');
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      expect(onTabChange).toHaveBeenLastCalledWith('workflows');
      expect(onTabChange).toHaveBeenCalledTimes(2);
    } finally {
      unsubscribe();
    }

    window.dispatchEvent(new PopStateEvent('popstate'));
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(onTabChange).toHaveBeenCalledTimes(2);
  });

  it('rolls back canceled Back and Forward popstate via history.go with one-shot suppression', () => {
    const onTabChange = vi.fn();
    const unsubscribe = subscribeToNavigation(onTabChange);
    try {
      const goSpy = vi.spyOn(window.history, 'go').mockImplementation(() => {});

      navigateToTab('tasks');
      navigateToTab('settings');
      expect(window.history.state).toEqual({ tab: 'settings', historyIdx: 2 });

      // Simulate browser Back from settings (idx 2) to tasks (idx 1)
      window.history.replaceState({ tab: 'tasks', historyIdx: 1 }, '', '/tasks');
      window.dispatchEvent(new PopStateEvent('popstate'));
      expect(onTabChange).toHaveBeenCalledTimes(1);
      expect(onTabChange).toHaveBeenLastCalledWith('tasks');

      // Cancel navigation -> rolls forward by +1 without replaceState
      const replaceSpy = vi.spyOn(window.history, 'replaceState');
      rollbackHistoryNavigation('settings');
      expect(goSpy).toHaveBeenCalledWith(1);
      expect(replaceSpy).not.toHaveBeenCalled();

      // The resulting rollback popstate is suppressed once
      window.dispatchEvent(new PopStateEvent('popstate'));
      expect(onTabChange).toHaveBeenCalledTimes(1);

      // Next genuine popstate is delivered normally
      window.history.replaceState({ tab: 'tasks', historyIdx: 1 }, '', '/tasks');
      window.dispatchEvent(new PopStateEvent('popstate'));
      expect(onTabChange).toHaveBeenCalledTimes(2);
      commitHistoryNavigation();

      // Simulate browser Forward from tasks (idx 1) to settings (idx 2) and cancel
      window.history.replaceState({ tab: 'settings', historyIdx: 2 }, '', '/settings');
      window.dispatchEvent(new PopStateEvent('popstate'));
      expect(onTabChange).toHaveBeenCalledTimes(3);

      rollbackHistoryNavigation('tasks');
      expect(goSpy).toHaveBeenLastCalledWith(-1);
    } finally {
      unsubscribe();
    }
  });

  it('deduplicates hash-mode popstate + hashchange pairs while navigation is uncommitted', () => {
    window.history.replaceState(null, '', '/sub/#/');
    getInitialTab();
    navigateToTab('workflows');
    expect(window.history.state).toEqual({ tab: 'workflows', historyIdx: 1 });

    const onTabChange = vi.fn();
    const unsubscribe = subscribeToNavigation(onTabChange);
    try {
      // Simulate browser Back in hash mode: popstate fires immediately followed by hashchange
      window.history.replaceState({ tab: 'dashboard', historyIdx: 0 }, '', '/sub/#/');
      window.dispatchEvent(new PopStateEvent('popstate'));
      window.dispatchEvent(new HashChangeEvent('hashchange'));

      expect(onTabChange).toHaveBeenCalledTimes(1);
      expect(onTabChange).toHaveBeenLastCalledWith('dashboard');
    } finally {
      unsubscribe();
    }
  });

  it('clears suppressNextPop when history.go is a silent no-op and across lifecycle resets', () => {
    vi.useFakeTimers();
    try {
      const goSpy = vi.spyOn(window.history, 'go').mockImplementation(() => {});
      const onTabChange = vi.fn();
      const unsubscribe = subscribeToNavigation(onTabChange);
      try {
        navigateToTab('tasks');
        window.history.replaceState({ tab: 'dashboard', historyIdx: 0 }, '', '/');
        rollbackHistoryNavigation('tasks');
        expect(goSpy).toHaveBeenCalledWith(1);

        // Silent no-op: no popstate arrives, fallback timer clears suppression
        vi.advanceTimersByTime(200);

        window.dispatchEvent(new PopStateEvent('popstate'));
        expect(onTabChange).toHaveBeenCalledTimes(1);
        expect(onTabChange).toHaveBeenLastCalledWith('dashboard');

        // navigateToTab also clears any armed suppression immediately
        rollbackHistoryNavigation('tasks');
        navigateToTab('settings');
        window.history.replaceState({ tab: 'drives', historyIdx: 1 }, '', '/drives');
        window.dispatchEvent(new PopStateEvent('popstate'));
        expect(onTabChange).toHaveBeenCalledTimes(2);
        expect(onTabChange).toHaveBeenLastCalledWith('drives');
      } finally {
        unsubscribe();
      }

      // getInitialTab clears any armed suppression before subscribing again
      window.history.replaceState({ tab: 'tasks', historyIdx: 1 }, '', '/tasks');
      getInitialTab();
      const onTabChangeAfterReset = vi.fn();
      const unsubscribeAfterReset = subscribeToNavigation(onTabChangeAfterReset);
      try {
        window.history.replaceState({ tab: 'logs', historyIdx: 0 }, '', '/logs');
        window.dispatchEvent(new PopStateEvent('popstate'));
        expect(onTabChangeAfterReset).toHaveBeenCalledTimes(1);
        expect(onTabChangeAfterReset).toHaveBeenLastCalledWith('logs');
      } finally {
        unsubscribeAfterReset();
      }
    } finally {
      vi.useRealTimers();
    }
  });

  it('reconciles browser URL on commitHistoryNavigation when re-entrant hops left URL mismatched', () => {
    navigateToTab('workflows');
    expect(window.location.pathname).toBe('/workflows');

    // Simulate confirm after a re-entrant hop left URL on /workflows while confirming dashboard
    commitHistoryNavigation('dashboard');
    expect(window.location.pathname).toBe('/');
    expect(window.history.state).toEqual({ tab: 'dashboard', historyIdx: 2 });
  });

  it('falls back safely to replaceState when history.state has no numeric historyIdx', () => {
    window.history.replaceState(null, '', '/sub/#/tasks');
    getInitialTab();
    navigateToTab('settings');

    // External hash jump leaves history.state without historyIdx
    window.history.replaceState(null, '', '/sub/#/logs');
    const goSpy = vi.spyOn(window.history, 'go');
    const replaceSpy = vi.spyOn(window.history, 'replaceState');

    rollbackHistoryNavigation('settings');
    expect(goSpy).not.toHaveBeenCalled();
    expect(replaceSpy).toHaveBeenCalledWith(
      { tab: 'settings', historyIdx: 1 },
      '',
      '/sub/#/settings'
    );
    expect(window.location.hash).toBe('#/settings');
  });

  it('handles rollback delta=0, history.go failure fallback, preserveCommittedIdx, and hashchange guards', () => {
    const onTabChange = vi.fn();
    const unsubscribe = subscribeToNavigation(onTabChange);
    try {
      navigateToTab('tasks');
      expect(window.history.state).toEqual({ tab: 'tasks', historyIdx: 1 });

      // delta === 0 returns early without calling history.go or replaceState
      const goSpy = vi.spyOn(window.history, 'go');
      const replaceSpy = vi.spyOn(window.history, 'replaceState');
      rollbackHistoryNavigation('tasks', { targetHistoryIdx: 1 });
      expect(goSpy).not.toHaveBeenCalled();
      expect(replaceSpy).not.toHaveBeenCalled();

      // When history.go throws, suppression is cleared and fallback replaceState runs
      goSpy.mockImplementationOnce(() => {
        throw new Error('go failed');
      });
      rollbackHistoryNavigation('settings', { targetHistoryIdx: 0 });
      expect(goSpy).toHaveBeenCalledWith(-1);
      expect(window.location.pathname).toBe('/settings');

      // When history.state has no numeric historyIdx and preserveCommittedIdx is true, skip replaceState
      window.history.replaceState(null, '', '/logs');
      replaceSpy.mockClear();
      rollbackHistoryNavigation('settings', { preserveCommittedIdx: true });
      expect(replaceSpy).not.toHaveBeenCalled();

      // hashchange while suppressNextPop is armed is ignored
      window.history.replaceState({ tab: 'tasks', historyIdx: 0 }, '', '/sub/#/tasks');
      getInitialTab();
      navigateToTab('drives');
      window.history.replaceState({ tab: 'tasks', historyIdx: 0 }, '', '/sub/#/tasks');
      goSpy.mockImplementationOnce(() => {});
      rollbackHistoryNavigation('drives');
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      expect(onTabChange).not.toHaveBeenCalled();

      // hashchange matching committed historyIdx and tab is ignored
      navigateToTab('workflows');
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      expect(onTabChange).not.toHaveBeenCalled();

      // Hash-mode replaceState failure falls back to setting window.location.hash
      replaceSpy.mockImplementationOnce(() => {
        throw new Error('replaceState blocked');
      });
      navigateToTab('emby', { replace: true });
      expect(window.location.hash).toBe('#/emby');
    } finally {
      unsubscribe();
    }
  });

  it('no-ops safely across navigation helpers when window is undefined (SSR)', () => {
    vi.stubGlobal('window', undefined);
    try {
      expect(getInitialTab()).toBe('dashboard');
      expect(() => navigateToTab('tasks')).not.toThrow();
      expect(() => commitHistoryNavigation('tasks')).not.toThrow();
      expect(() => rollbackHistoryNavigation('dashboard')).not.toThrow();
      const unsubscribe = subscribeToNavigation(vi.fn());
      expect(() => unsubscribe()).not.toThrow();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('strips query/fragment suffixes in hash routes and guards non-finite targetHistoryIdx', () => {
    expect(parseTabFromLocation({ pathname: '/', hash: '#/tasks?tab=all&page=2' })).toBe('tasks');
    expect(parseTabFromLocation({ pathname: '/', hash: '#/workflows#section-1' })).toBe(
      'workflows'
    );
    expect(
      parseTabFromLocation({
        pathname: undefined as unknown as string,
        hash: undefined as unknown as string,
      })
    ).toBe('dashboard');
    expect(
      shouldUseHashRouting({
        protocol: 'https:',
        pathname: undefined as unknown as string,
        hash: undefined as unknown as string,
      })
    ).toBe(false);

    navigateToTab('tasks');
    const goSpy = vi.spyOn(window.history, 'go');
    rollbackHistoryNavigation('drives', { targetHistoryIdx: Number.NaN });
    expect(goSpy).not.toHaveBeenCalled();
    expect(window.location.pathname).toBe('/drives');

    rollbackHistoryNavigation('settings', { targetHistoryIdx: Number.POSITIVE_INFINITY });
    expect(goSpy).not.toHaveBeenCalled();
    expect(window.location.pathname).toBe('/settings');
  });
});
