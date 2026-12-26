import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import * as brandIconStore from '../stores/brandIconStore';
import { setPageSubTitle } from '../stores/pageTitleStore';
import type { ModuleTabKey } from '../types/common';
import { useAppShellEffects } from './useAppShellEffects';

describe('useAppShellEffects', () => {
  beforeEach(() => {
    setPageSubTitle(null);
    document.title = '';
  });

  afterEach(() => {
    setPageSubTitle(null);
    vi.restoreAllMocks();
  });

  it('syncs brandIcon prop and probes authStatus when authRequired is true', async () => {
    const setBrandIconSpy = vi
      .spyOn(brandIconStore, 'setBrandIcon')
      .mockReturnValue('swiss-cobalt');
    const authStatusSpy = vi
      .spyOn(authApi, 'authStatus')
      .mockResolvedValueOnce({ auth_enabled: true, brand_icon: 'ember-prism' });

    const { rerender } = renderHook(
      ({ authRequired, brandIcon }: { authRequired: boolean; brandIcon?: string }) =>
        useAppShellEffects({
          authRequired,
          activeTab: 'dashboard',
          brandIcon,
          onToggleCommandPalette: vi.fn(),
        }),
      {
        initialProps: { authRequired: false, brandIcon: 'swiss-cobalt' } as {
          authRequired: boolean;
          brandIcon?: string;
        },
      }
    );

    expect(setBrandIconSpy).toHaveBeenCalledWith('swiss-cobalt');
    expect(authStatusSpy).not.toHaveBeenCalled();

    rerender({ authRequired: true, brandIcon: undefined });
    await act(async () => {
      await Promise.resolve();
    });
    expect(authStatusSpy).toHaveBeenCalledTimes(1);
    expect(setBrandIconSpy).toHaveBeenCalledWith('ember-prism');
  });

  it('ignores authStatus probe errors and late resolutions after unmount', async () => {
    const setBrandIconSpy = vi
      .spyOn(brandIconStore, 'setBrandIcon')
      .mockReturnValue('swiss-cobalt');

    let capturedSignal: AbortSignal | undefined;
    let resolveLate!: (value: { auth_enabled: boolean; brand_icon?: string }) => void;
    vi.spyOn(authApi, 'authStatus')
      .mockRejectedValueOnce(new Error('offline'))
      .mockImplementationOnce(
        (opts) =>
          new Promise((resolve) => {
            capturedSignal = opts?.signal;
            resolveLate = resolve;
          })
      );

    const first = renderHook(() =>
      useAppShellEffects({
        authRequired: true,
        activeTab: 'dashboard',
        onToggleCommandPalette: vi.fn(),
      })
    );
    await act(async () => {
      await Promise.resolve();
    });
    expect(setBrandIconSpy).not.toHaveBeenCalled();
    first.unmount();

    const second = renderHook(() =>
      useAppShellEffects({
        authRequired: true,
        activeTab: 'dashboard',
        onToggleCommandPalette: vi.fn(),
      })
    );
    expect(capturedSignal?.aborted).toBe(false);
    second.unmount();
    expect(capturedSignal?.aborted).toBe(true);

    await act(async () => {
      resolveLate({ auth_enabled: true, brand_icon: 'late-icon' });
      await Promise.resolve();
    });
    expect(setBrandIconSpy).not.toHaveBeenCalled();
  });

  it('updates document.title based on authRequired, activeTab, and pageSubTitle', () => {
    const { rerender } = renderHook(
      ({ authRequired, activeTab }: { authRequired: boolean; activeTab: ModuleTabKey }) =>
        useAppShellEffects({
          authRequired,
          activeTab,
          onToggleCommandPalette: vi.fn(),
        }),
      { initialProps: { authRequired: true, activeTab: 'dashboard' as ModuleTabKey } }
    );

    expect(document.title).toBe('登录 · StrmFlow');

    rerender({ authRequired: false, activeTab: 'tasks' });
    expect(document.title).toBe('同步任务 · StrmFlow');

    act(() => {
      setPageSubTitle('电影库');
    });
    expect(document.title).toBe('电影库 · 同步任务 · StrmFlow');

    act(() => {
      setPageSubTitle(null);
    });
    expect(document.title).toBe('同步任务 · StrmFlow');
  });

  it('toggles command palette on Meta+K and Ctrl+K only when authenticated', () => {
    const onToggleCommandPalette = vi.fn();
    const { rerender, unmount } = renderHook(
      ({ authRequired }: { authRequired: boolean }) =>
        useAppShellEffects({
          authRequired,
          activeTab: 'dashboard',
          onToggleCommandPalette,
        }),
      { initialProps: { authRequired: true } }
    );

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }));
    expect(onToggleCommandPalette).not.toHaveBeenCalled();

    rerender({ authRequired: false });

    const metaEvent = new KeyboardEvent('keydown', { key: 'K', metaKey: true, cancelable: true });
    window.dispatchEvent(metaEvent);
    expect(metaEvent.defaultPrevented).toBe(true);
    expect(onToggleCommandPalette).toHaveBeenCalledTimes(1);

    const ctrlEvent = new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, cancelable: true });
    window.dispatchEvent(ctrlEvent);
    expect(ctrlEvent.defaultPrevented).toBe(true);
    expect(onToggleCommandPalette).toHaveBeenCalledTimes(2);

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', ctrlKey: true }));
    expect(onToggleCommandPalette).toHaveBeenCalledTimes(2);

    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, isComposing: true })
    );
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, altKey: true }));
    expect(onToggleCommandPalette).toHaveBeenCalledTimes(2);

    unmount();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }));
    expect(onToggleCommandPalette).toHaveBeenCalledTimes(2);
  });
});
