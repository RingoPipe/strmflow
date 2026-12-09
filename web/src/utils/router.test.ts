import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MODULE_TABS,
  getHashForTab,
  getInitialTab,
  getPathForTab,
  isModuleTabKey,
  navigateToTab,
  parseTabFromLocation,
  shouldUseHashRouting,
  subscribeToNavigation,
} from './router';

describe('router helpers', () => {
  beforeEach(() => {
    window.history.replaceState(null, '', '/');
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

  it('reads initial tab from window.location', () => {
    window.history.replaceState(null, '', '/settings');
    expect(getInitialTab()).toBe('settings');

    window.history.replaceState(null, '', '/#/logs');
    expect(getInitialTab()).toBe('logs');
  });

  it('navigates using pathname pushState/replaceState and skips redundant updates', () => {
    const pushSpy = vi.spyOn(window.history, 'pushState');
    const replaceSpy = vi.spyOn(window.history, 'replaceState');

    // Already at '/' (dashboard) -> no-op
    navigateToTab('dashboard');
    expect(pushSpy).not.toHaveBeenCalled();
    expect(replaceSpy).not.toHaveBeenCalled();

    navigateToTab('tasks');
    expect(pushSpy).toHaveBeenCalledTimes(1);
    expect(pushSpy).toHaveBeenLastCalledWith({ tab: 'tasks' }, '', '/tasks');
    expect(window.location.pathname).toBe('/tasks');

    // Navigating to same tab again is a no-op
    navigateToTab('tasks');
    expect(pushSpy).toHaveBeenCalledTimes(1);

    // Replace mode updates without pushing
    navigateToTab('drives', { replace: true });
    expect(replaceSpy).toHaveBeenCalledTimes(1);
    expect(replaceSpy).toHaveBeenLastCalledWith({ tab: 'drives' }, '', '/drives');
    expect(window.location.pathname).toBe('/drives');
  });

  it('navigates using hash mode when hash routing is active and preserves query string', () => {
    window.history.replaceState(null, '', '/custom-prefix/?foo=1#/tasks');
    const pushSpy = vi.spyOn(window.history, 'pushState');
    const replaceSpy = vi.spyOn(window.history, 'replaceState');

    // Already at '#/tasks' -> no-op
    navigateToTab('tasks');
    expect(pushSpy).not.toHaveBeenCalled();

    navigateToTab('notify');
    expect(pushSpy).toHaveBeenCalledWith({ tab: 'notify' }, '', '/custom-prefix/?foo=1#/notify');
    expect(window.location.hash).toBe('#/notify');

    navigateToTab('dashboard', { replace: true });
    expect(replaceSpy).toHaveBeenCalledWith({ tab: 'dashboard' }, '', '/custom-prefix/?foo=1#/');
    expect(window.location.hash).toBe('#/');
  });

  it('falls back to window.location.hash when history API throws', () => {
    vi.spyOn(window.history, 'pushState').mockImplementation(() => {
      throw new Error('SecurityError');
    });

    navigateToTab('storage');
    expect(window.location.hash).toBe('#/storage');

    // Now hash routing is active; verify hash branch catch fallback too
    navigateToTab('emby');
    expect(window.location.hash).toBe('#/emby');
  });

  it('subscribes to popstate and hashchange events and cleans up listeners', () => {
    const onTabChange = vi.fn();
    const unsubscribe = subscribeToNavigation(onTabChange);

    window.history.replaceState(null, '', '/records');
    window.dispatchEvent(new PopStateEvent('popstate'));
    expect(onTabChange).toHaveBeenLastCalledWith('records');

    window.history.replaceState(null, '', '/#/workflows');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(onTabChange).toHaveBeenLastCalledWith('workflows');
    expect(onTabChange).toHaveBeenCalledTimes(2);

    unsubscribe();
    window.dispatchEvent(new PopStateEvent('popstate'));
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(onTabChange).toHaveBeenCalledTimes(2);
  });
});
