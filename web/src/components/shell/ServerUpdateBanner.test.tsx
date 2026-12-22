import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { ServerUpdateBanner } from './ServerUpdateBanner';

describe('ServerUpdateBanner', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders nothing when pendingServerBuild is null', () => {
    render(
      <ServerUpdateBanner pendingServerBuild={null} hasUnsavedChanges={false} onReload={vi.fn()} />
    );

    expect(screen.queryByRole('status', { name: '版本更新提示' })).not.toBeInTheDocument();
  });

  it('enters with animate-banner-in, triggers reload, and passes axe', async () => {
    const user = userEvent.setup();
    const onReload = vi.fn();
    const { container } = render(
      <ServerUpdateBanner
        pendingServerBuild="build-2"
        hasUnsavedChanges={false}
        onReload={onReload}
      />
    );

    const banner = screen.getByRole('status', { name: '版本更新提示' });
    expect(banner).toHaveAttribute('data-state', 'open');
    expect(banner.className).toContain('data-[state=open]:animate-banner-in');
    expect(banner.className).toContain('data-[state=closed]:animate-banner-out');
    expect(banner).not.toHaveAttribute('aria-hidden');
    expect(banner).not.toHaveAttribute('inert');
    expect(banner).toHaveTextContent('服务端已更新至新版本，点击立即刷新以加载最新界面。');

    await user.click(screen.getByRole('button', { name: '立即刷新' }));
    expect(onReload).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('retains snapshotted message while exiting, sets inert and pointer-events-none, and unmounts on animationEnd or fallback timer', () => {
    vi.useFakeTimers();

    const { container, rerender } = render(
      <ServerUpdateBanner
        pendingServerBuild="build-2"
        hasUnsavedChanges={true}
        onReload={vi.fn()}
      />
    );

    const openBanner = screen.getByRole('status', { name: '版本更新提示' });
    expect(openBanner).toHaveTextContent(
      '服务端已更新至新版本，当前存在未保存的修改；请先保存或放弃修改后再刷新页面。'
    );

    rerender(
      <ServerUpdateBanner pendingServerBuild={null} hasUnsavedChanges={false} onReload={vi.fn()} />
    );

    expect(screen.queryByRole('status', { name: '版本更新提示' })).not.toBeInTheDocument();
    const closingBanner = container.querySelector('section[data-state="closed"]');
    expect(closingBanner).not.toBeNull();
    expect(closingBanner).toHaveAttribute('aria-hidden', 'true');
    expect(closingBanner).toHaveAttribute('inert');
    expect(closingBanner?.className).toContain('pointer-events-none');
    expect(closingBanner).toHaveTextContent(
      '服务端已更新至新版本，当前存在未保存的修改；请先保存或放弃修改后再刷新页面。'
    );
    expect(screen.getByRole('button', { name: '立即刷新', hidden: true })).toBeDisabled();

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(container.querySelector('section[data-state]')).toBeNull();

    rerender(
      <ServerUpdateBanner
        pendingServerBuild="build-3"
        hasUnsavedChanges={false}
        onReload={vi.fn()}
      />
    );
    expect(screen.getByRole('status', { name: '版本更新提示' })).toHaveAttribute(
      'data-state',
      'open'
    );

    rerender(
      <ServerUpdateBanner pendingServerBuild={null} hasUnsavedChanges={false} onReload={vi.fn()} />
    );
    const secondClosing = container.querySelector('section[data-state="closed"]');
    expect(secondClosing).not.toBeNull();
    fireEvent.animationEnd(secondClosing!);
    expect(container.querySelector('section[data-state]')).toBeNull();
  });

  it('unmounts immediately under prefers-reduced-motion: reduce', () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(prefers-reduced-motion: reduce)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const { container, rerender } = render(
        <ServerUpdateBanner
          pendingServerBuild="build-rm"
          hasUnsavedChanges={false}
          onReload={vi.fn()}
        />
      );
      expect(screen.getByRole('status', { name: '版本更新提示' })).toBeInTheDocument();

      rerender(
        <ServerUpdateBanner
          pendingServerBuild={null}
          hasUnsavedChanges={false}
          onReload={vi.fn()}
        />
      );
      expect(container.querySelector('section[data-state]')).toBeNull();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });
});
