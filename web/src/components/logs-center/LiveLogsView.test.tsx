import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { getLogsSnapshot } from '../../stores/sse-log/state';
import { seedSseLogs, syncSseConnection } from '../../stores/sseLogStore';
import { installFetchRouter } from '../../test/fixtures';
import { MockEventSource } from '../../test/setup';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { LiveLogsView } from './LiveLogsView';
import { getToasts } from '../../stores/toastStore';

function renderLiveLogs() {
  const view = render(
    <ConfirmProvider>
      <LiveLogsView />
    </ConfirmProvider>
  );
  return { ...view };
}

describe('LiveLogsView', () => {
  it('renders empty state with accessible role=log attributes and zero axe violations', async () => {
    const { container } = renderLiveLogs();

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-relevant', 'additions');
    expect(screen.getByText('暂无日志')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /复制/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /导出 \.log/ })).toBeDisabled();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('filters by level and keyword, pauses/resumes SSE arrivals, and toggles sort/scroll lock', async () => {
    const user = userEvent.setup();
    syncSseConnection(true);
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-02T10:00:00Z',
        level: 'INFO',
        scope: 'gd_webhook',
        message: 'webhook received',
      },
      {
        id: 2,
        timestamp: '2026-01-02T10:00:01Z',
        level: 'ERROR',
        scope: 'strm_sync',
        message: 'failed to write strm',
      },
    ]);

    renderLiveLogs();

    expect(screen.getByText('2 条')).toBeInTheDocument();
    expect(screen.getByText('webhook received')).toBeInTheDocument();
    expect(screen.getByText('failed to write strm')).toBeInTheDocument();

    // Pause stream and verify aria-live="off" + delta badge
    await user.click(screen.getByRole('button', { name: /暂停/ }));
    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    expect(logRegion).toHaveAttribute('aria-live', 'off');

    act(() => {
      es.emitMessage({
        id: 3,
        timestamp: '2026-01-02T10:00:02Z',
        level: 'WARN',
        scope: 'emby',
        message: 'buffered warning',
      });
    });
    expect(await screen.findByText('+1')).toBeInTheDocument();
    expect(screen.queryByText('buffered warning')).not.toBeInTheDocument();

    // Resume stream
    await user.click(screen.getByRole('button', { name: /继续/ }));
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(await screen.findByText('buffered warning')).toBeInTheDocument();
    expect(screen.getByText('3 条')).toBeInTheDocument();

    // Switch to chronological order -> scroll lock active, toggle off and back on
    await user.click(screen.getByRole('button', { name: /最新在前/ }));
    const lockBtn = screen.getByRole('button', { name: /锁定滚动/ });
    expect(lockBtn).toHaveAttribute('aria-pressed', 'true');
    await user.click(lockBtn);
    expect(lockBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(lockBtn);
    expect(lockBtn).toHaveAttribute('aria-pressed', 'true');

    // After rAF settles, manual scroll away from bottom unlocks auto-scroll
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    Object.defineProperty(logRegion, 'scrollHeight', { configurable: true, value: 1200 });
    Object.defineProperty(logRegion, 'clientHeight', { configurable: true, value: 400 });
    Object.defineProperty(logRegion, 'scrollTop', {
      configurable: true,
      writable: true,
      value: 50,
    });
    fireEvent.scroll(logRegion);
    expect(lockBtn).toHaveAttribute('aria-pressed', 'false');

    // Filter by level + keyword
    await user.selectOptions(screen.getByLabelText('按日志级别筛选'), 'ERROR');
    expect(screen.getByText('1 条')).toBeInTheDocument();
    await user.type(screen.getByLabelText('筛选模块或关键字'), 'nonexistent');
    expect(screen.getByText('暂无日志')).toBeInTheDocument();
  });

  it('handles clipboard copy success/failure, log export error handling, and clear buffer flow', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const calls = installFetchRouter({
      'POST /api/logs/clear-mem': () => ({ ok: true }),
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-02T10:00:00Z',
        level: 'SUCCESS',
        scope: 'sync',
        message: 'sync completed',
      },
    ]);

    renderLiveLogs();

    // Copy success
    await user.click(screen.getByRole('button', { name: /复制/ }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        expect.stringContaining('[SUCCESS] [sync] sync completed')
      );
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 1 条日志' })
    );

    // Copy failure (clipboard rejects and execCommand fallback unavailable)
    writeText.mockRejectedValueOnce(new Error('denied'));
    const origExecCommand = document.execCommand;
    document.execCommand = vi.fn(() => false);
    await user.click(screen.getByRole('button', { name: /复制/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '复制日志失败' })
      );
    });
    document.execCommand = origExecCommand;

    // Export error path
    const origCreateObjectURL = URL.createObjectURL;
    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      writable: true,
      value: vi.fn(() => {
        throw new Error('blob error');
      }),
    });
    await user.click(screen.getByRole('button', { name: /导出 \.log/ }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'blob error' })
    );
    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      writable: true,
      value: origCreateObjectURL,
    });

    // Clear buffer confirmation
    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    await user.click(await screen.findByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已清空运行日志缓冲' })
      );
    });
    expect(calls.some((c) => c.url === '/api/logs/clear-mem')).toBe(true);
    expect(screen.getByText('暂无日志')).toBeInTheDocument();
  });

  it('uses responsive flex height instead of hardcoded viewport calc height on log container', () => {
    const { container } = renderLiveLogs();

    const rootWrapper = container.firstElementChild;
    expect(rootWrapper).toHaveClass('flex', 'flex-1', 'min-h-0', 'flex-col', 'gap-3');
    expect(rootWrapper).not.toHaveClass('space-y-3');

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    expect(logRegion).toHaveClass('flex-1', 'min-h-[240px]', 'overflow-y-auto');
    expect(logRegion).not.toHaveClass('h-[calc(100vh-165px)]', 'min-h-[440px]');
  });

  it('displays disconnect banner and manual reconnect controls when disconnected and hides them once reconnected', async () => {
    const user = userEvent.setup();
    const { container } = renderLiveLogs();

    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(screen.getByRole('alert')).toHaveTextContent('实时日志流已断开，新日志暂不会自动推送。');
    expect(screen.getByRole('button', { name: /重新连接/ })).toBeInTheDocument();
    const bannerReconnectBtn = screen.getByRole('button', { name: '立即重连' });
    expect(bannerReconnectBtn).toBeInTheDocument();
    expect(bannerReconnectBtn).toHaveClass('max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');
    expect(bannerReconnectBtn).not.toHaveClass('focus-visible:outline-none');

    const disconnectedAxe = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(disconnectedAxe.violations).toEqual([]);

    await user.click(screen.getByRole('button', { name: '立即重连' }));
    expect(MockEventSource.instances).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    act(() => {
      MockEventSource.instances[0].emitOpen();
    });
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /重新连接/ })).not.toBeInTheDocument();

    act(() => {
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
    });
    expect(screen.getByRole('alert')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /重新连接/ }));
    expect(MockEventSource.instances).toHaveLength(2);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('wires runtime log level toggle in toolbar to logs API', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/logs/level': () => ({
        effective_level: 'info',
        configured_level: 'info',
        overridden: false,
      }),
      'PUT /api/logs/level': () => ({
        effective_level: 'debug',
        configured_level: 'debug',
        overridden: false,
      }),
    });

    renderLiveLogs();

    const debugBtn = await screen.findByRole('button', { name: /Debug/ });
    await user.click(debugBtn);

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/logs/level')).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已开启 Debug 调试日志模式' })
    );
  });

  it('exposes aria-pressed on pause toggle and ignores post-unmount clear buffer completion', async () => {
    const user = userEvent.setup();
    let resolveClear!: (val: { ok: boolean }) => void;
    const calls = installFetchRouter({
      'POST /api/logs/clear-mem': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveClear = resolve;
        }),
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-02T10:00:00Z',
        level: 'INFO',
        scope: 'sync',
        message: 'pending clear entry',
      },
    ]);

    const { unmount } = renderLiveLogs();

    const pauseBtn = screen.getByRole('button', { name: /暂停/ });
    expect(pauseBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(pauseBtn);
    expect(screen.getByRole('button', { name: /继续/ })).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    await user.click(await screen.findByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/logs/clear-mem')).toBe(true);
    });

    const toastsBefore = getToasts().length;
    unmount();
    resolveClear({ ok: true });
    await waitFor(() => {
      expect(getLogsSnapshot()).toEqual([]);
    });
    expect(getToasts()).toHaveLength(toastsBefore);
  });

  it('deduplicates concurrent clear buffer clicks while clear request is in flight', async () => {
    const user = userEvent.setup();
    let resolveClear!: (val: { ok: boolean }) => void;
    const calls = installFetchRouter({
      'POST /api/logs/clear-mem': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveClear = resolve;
        }),
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-02T10:00:00Z',
        level: 'INFO',
        scope: 'sync',
        message: 'in-flight clear entry',
      },
    ]);

    renderLiveLogs();

    const clearBtn = screen.getByRole('button', { name: /清空缓冲/ });
    await user.click(clearBtn);
    await user.click(await screen.findByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(calls.filter((c) => c.url === '/api/logs/clear-mem')).toHaveLength(1);
    });

    await user.click(clearBtn);
    expect(screen.queryByRole('button', { name: '确认清空' })).not.toBeInTheDocument();
    expect(calls.filter((c) => c.url === '/api/logs/clear-mem')).toHaveLength(1);

    resolveClear({ ok: true });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已清空运行日志缓冲' })
      );
    });

    await user.click(clearBtn);
    expect(await screen.findByRole('button', { name: '确认清空' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
  });

  it('filters by module scope via dropdown and row badge click, and resets restrictive level filter when enabling Debug mode', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/logs/level': () => ({
        effective_level: 'info',
        configured_level: 'info',
        overridden: false,
      }),
      'PUT /api/logs/level': () => ({
        effective_level: 'debug',
        configured_level: 'debug',
        overridden: false,
      }),
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-02T10:00:00Z',
        level: 'INFO',
        scope: 'MediaCatalog',
        message: 'catalog updated',
      },
      {
        id: 2,
        timestamp: '2026-01-02T10:00:01Z',
        level: 'DEBUG',
        scope: 'TMDB',
        message: 'tmdb season fetched',
      },
      {
        id: 3,
        timestamp: '2026-01-02T10:00:02Z',
        level: 'ERROR',
        scope: 'Emby',
        message: 'emby timeout',
      },
    ]);

    renderLiveLogs();

    const scopeSelect = screen.getByLabelText('按模块筛选') as HTMLSelectElement;
    await user.selectOptions(scopeSelect, 'MediaCatalog');
    expect(screen.getByText('1 条')).toBeInTheDocument();
    expect(screen.getByText('catalog updated')).toBeInTheDocument();

    // Clicking active [MediaCatalog] pill toggles filter back to ALL
    await user.click(screen.getByRole('button', { name: '[MediaCatalog]' }));
    expect(scopeSelect.value).toBe('ALL');
    expect(screen.getByText('3 条')).toBeInTheDocument();

    // Restrict level to ERROR, then enable Debug mode -> level resets to ALL so DEBUG log becomes visible
    const levelSelect = screen.getByLabelText('按日志级别筛选') as HTMLSelectElement;
    await user.selectOptions(levelSelect, 'ERROR');
    expect(screen.getByText('1 条')).toBeInTheDocument();

    const debugBtn = await screen.findByRole('button', { name: /Debug/ });
    await user.click(debugBtn);
    await waitFor(() => {
      expect(levelSelect.value).toBe('ALL');
    });
    expect(screen.getByText('tmdb season fetched')).toBeInTheDocument();
  });
});
