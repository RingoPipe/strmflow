import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { LogsCenterPanel } from './LogsCenterPanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { seedSseLogs, syncSseConnection } from '../stores/sseLogStore';
import { MAX_LOG_ENTRIES } from '../stores/sse-log/types';
import { getToasts } from '../stores/toastStore';
import { MockEventSource } from '../test/setup';
import { installFetchRouter } from '../test/fixtures';

describe('LogsCenterPanel ARIA live log and execution record tabs', () => {
  it('exposes role=log with pause-aware aria-live on the live SSE log container', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/logs': () => [],
      'POST /api/logs/clear': () => ({ ok: true }),
    });

    syncSseConnection(true);
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    render(
      <ConfirmProvider>
        <LogsCenterPanel mode="logs" />
      </ConfirmProvider>
    );

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-relevant', 'additions');

    act(() => {
      es.emitMessage({
        id: 1,
        timestamp: '2026-01-01T00:00:00Z',
        level: 'INFO',
        scope: 'sync',
        message: '同步任务已启动',
      });
    });

    expect(await screen.findByText('同步任务已启动')).toBeInTheDocument();

    // Pause live stream -> aria-live switches to "off" and new messages are buffered
    await user.click(screen.getByRole('button', { name: /暂停/ }));
    expect(logRegion).toHaveAttribute('aria-live', 'off');

    act(() => {
      es.emitMessage({
        id: 2,
        timestamp: '2026-01-01T00:00:05Z',
        level: 'WARN',
        scope: 'sync',
        message: '暂停期间的日志',
      });
    });
    expect(screen.queryByText('暂停期间的日志')).not.toBeInTheDocument();

    // Resume live stream -> aria-live returns to "polite" and buffered messages appear
    await user.click(screen.getByRole('button', { name: /继续/ }));
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(await screen.findByText('暂停期间的日志')).toBeInTheDocument();
  });

  it('wires execution records UnderlineTabs with tablist, tabpanel, and arrow-key navigation', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media': () => ({
        emby_summaries: [],
        recent_added: [],
        recent_deleted: [],
        generated_at: '2026-01-01T00:00:00Z',
      }),
    });

    render(<LogsCenterPanel mode="records" />);

    const tablist = screen.getByRole('tablist', { name: '执行记录视图' });
    expect(tablist).toBeInTheDocument();

    const batchesTab = screen.getByRole('tab', { name: /执行批次记录/ });
    const mediaTab = screen.getByRole('tab', { name: /媒体增删明细/ });
    expect(batchesTab).toHaveAttribute('aria-selected', 'true');
    expect(mediaTab).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByRole('tabpanel', { name: /执行批次记录/ })).toBeInTheDocument();

    act(() => {
      batchesTab.focus();
    });
    await user.keyboard('{ArrowRight}');
    expect(mediaTab).toHaveFocus();
    expect(mediaTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: /媒体增删明细/ })).toBeInTheDocument();
  });

  it('virtualizes 500 buffered logs without calling toLocaleTimeString during render or filtering and updates Toolbar count', async () => {
    const user = userEvent.setup();
    const logs = Array.from({ length: 500 }, (_, i) => ({
      id: i + 1,
      timestamp: `2026-01-01T12:${String(Math.floor(i / 60)).padStart(2, '0')}:${String(
        i % 60
      ).padStart(2, '0')}Z`,
      level: i % 10 === 0 ? 'ERROR' : 'INFO',
      scope: i % 10 === 0 ? 'strm_sync' : 'gd_webhook',
      message: `log-entry-${i + 1}`,
    }));
    seedSseLogs(logs);

    const localeSpy = vi.spyOn(Date.prototype, 'toLocaleTimeString');

    render(
      <ConfirmProvider>
        <LogsCenterPanel mode="logs" />
      </ConfirmProvider>
    );

    expect(screen.getByRole('heading', { level: 1, name: '运行日志' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: '实时日志流' })).toBeInTheDocument();
    expect(screen.getByText('500 条')).toBeInTheDocument();

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    const renderedRows = logRegion.querySelectorAll('[data-index]');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(80);
    expect(localeSpy).not.toHaveBeenCalled();

    // Filter by level ERROR -> 50 matches
    await user.selectOptions(screen.getByLabelText('按日志级别筛选'), 'ERROR');
    expect(screen.getByText('50 条')).toBeInTheDocument();
    expect(localeSpy).not.toHaveBeenCalled();

    // Filter by keyword -> 1 match
    await user.type(screen.getByLabelText('筛选模块或关键字'), 'log-entry-101');
    expect(screen.getByText('1 条')).toBeInTheDocument();
    expect(screen.getByText('log-entry-101')).toBeInTheDocument();
    expect(localeSpy).not.toHaveBeenCalled();

    localeSpy.mockRestore();
  });

  it('tracks paused arrival badge, toggles chronological scroll lock, and copies/exports filtered logs', async () => {
    const user = userEvent.setup();
    const origClipboard = navigator.clipboard;
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    try {
      syncSseConnection(true);
      const es = MockEventSource.instances[MockEventSource.instances.length - 1];

      seedSseLogs([
        {
          id: 1,
          timestamp: '2026-01-01T14:22:08Z',
          level: 'INFO',
          scope: 'gd_webhook',
          message: 'first event',
        },
        {
          id: 2,
          timestamp: '2026-01-01T14:22:09Z',
          level: 'ERROR',
          scope: 'strm_sync',
          message: 'error event',
        },
      ]);

      render(
        <ConfirmProvider>
          <LogsCenterPanel mode="logs" />
        </ConfirmProvider>
      );

      // Pause and emit 3 new SSE events -> resume button shows +3 badge
      await user.click(screen.getByRole('button', { name: /暂停/ }));
      act(() => {
        for (let i = 3; i <= 5; i++) {
          es.emitMessage({
            id: i,
            timestamp: '2026-01-01T14:22:10Z',
            level: 'INFO',
            scope: 'strm_sync',
            message: `paused-event-${i}`,
          });
        }
      });

      expect(await screen.findByText('+3')).toBeInTheDocument();
      expect(screen.queryByText('paused-event-5')).not.toBeInTheDocument();

      // Resume clears badge and displays arrived logs
      await user.click(screen.getByRole('button', { name: /继续/ }));
      expect(await screen.findByText('paused-event-5')).toBeInTheDocument();
      expect(screen.queryByText('+3')).not.toBeInTheDocument();

      // Switch to chronological order (最早在前) -> enables auto-scroll lock
      const rafQueue: FrameRequestCallback[] = [];
      const origRaf = window.requestAnimationFrame;
      const origCancelRaf = window.cancelAnimationFrame;
      window.requestAnimationFrame = ((cb: FrameRequestCallback) => {
        rafQueue.push(cb);
        return rafQueue.length;
      }) as typeof window.requestAnimationFrame;
      window.cancelAnimationFrame = (() => {}) as typeof window.cancelAnimationFrame;
      try {
        await user.click(screen.getByRole('button', { name: /最新在前/ }));
        const lockBtn = screen.getByRole('button', { name: /锁定滚动/ });
        expect(lockBtn).toHaveAttribute('aria-pressed', 'true');

        // Scroll event fired during programmatic scroll / dynamic reflow does NOT disengage lock
        const logRegion = screen.getByRole('log', { name: '实时运行日志' });
        Object.defineProperty(logRegion, 'scrollHeight', { configurable: true, value: 2000 });
        Object.defineProperty(logRegion, 'clientHeight', { configurable: true, value: 480 });
        Object.defineProperty(logRegion, 'scrollTop', {
          configurable: true,
          writable: true,
          value: 100,
        });
        fireEvent.scroll(logRegion);
        expect(lockBtn).toHaveAttribute('aria-pressed', 'true');

        // After programmatic scroll rAF settles, user scrolling away from bottom disengages lock
        act(() => {
          while (rafQueue.length > 0) {
            const cb = rafQueue.shift();
            cb?.(performance.now());
          }
        });
        logRegion.scrollTop = 100;
        fireEvent.scroll(logRegion);
        expect(lockBtn).toHaveAttribute('aria-pressed', 'false');
      } finally {
        window.requestAnimationFrame = origRaf;
        window.cancelAnimationFrame = origCancelRaf;
      }

      // Filter to ERROR only, then copy and export
      await user.selectOptions(screen.getByLabelText('按日志级别筛选'), 'ERROR');
      expect(screen.getByText('1 条')).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: /复制/ }));
      await waitFor(() => {
        expect(writeText).toHaveBeenCalledTimes(1);
      });
      expect(writeText.mock.calls[0][0]).toContain('[ERROR] [strm_sync] error event');
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已复制 1 条日志' })
      );

      const origCreateObjectURL = URL.createObjectURL;
      const origRevokeObjectURL = URL.revokeObjectURL;
      const createUrlMock = vi.fn().mockReturnValue('blob:mock-log');
      const revokeUrlMock = vi.fn();
      Object.defineProperty(URL, 'createObjectURL', {
        configurable: true,
        writable: true,
        value: createUrlMock,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        configurable: true,
        writable: true,
        value: revokeUrlMock,
      });
      const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

      try {
        await user.click(screen.getByRole('button', { name: /导出 \.log/ }));
        expect(createUrlMock).toHaveBeenCalledTimes(1);
        expect(clickSpy).toHaveBeenCalledTimes(1);
        expect(revokeUrlMock).toHaveBeenCalledWith('blob:mock-log');
        expect(getToasts()).toContainEqual(
          expect.objectContaining({ type: 'success', text: '已导出 1 条日志' })
        );
      } finally {
        Object.defineProperty(URL, 'createObjectURL', {
          configurable: true,
          writable: true,
          value: origCreateObjectURL,
        });
        Object.defineProperty(URL, 'revokeObjectURL', {
          configurable: true,
          writable: true,
          value: origRevokeObjectURL,
        });
        clickSpy.mockRestore();
      }
    } finally {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: origClipboard,
      });
    }
  });

  it('guards clear buffer behind ConfirmDialog and reports success or API error via notify', async () => {
    const user = userEvent.setup();
    let failClear = false;

    const calls = installFetchRouter({
      'POST /api/logs/clear-mem': () => {
        if (failClear) {
          return new Response(JSON.stringify({ error: 'clear failed' }), {
            status: 500,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        return { ok: true };
      },
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-01T14:22:08Z',
        level: 'INFO',
        scope: 'sync',
        message: 'to-be-cleared',
      },
    ]);

    render(
      <ConfirmProvider>
        <LogsCenterPanel mode="logs" />
      </ConfirmProvider>
    );

    expect(screen.getByText('to-be-cleared')).toBeInTheDocument();

    // Cancel confirmation -> no API call
    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(calls.filter((c) => c.url === '/api/logs/clear-mem')).toHaveLength(0);
    expect(screen.getByText('to-be-cleared')).toBeInTheDocument();

    // API failure -> shows error toast
    failClear = true;
    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    await user.click(await screen.findByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.stringContaining('clear failed') })
      );
    });
    expect(screen.getByText('to-be-cleared')).toBeInTheDocument();

    // API success -> clears buffer and shows success toast
    failClear = false;
    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    await user.click(await screen.findByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已清空运行日志缓冲' })
      );
    });
    expect(screen.getByText('暂无日志')).toBeInTheDocument();
  });

  it(`keeps auto-scrolling at the ${MAX_LOG_ENTRIES}-entry ring buffer cap and renders WCAG AA text-slate-400 timestamps`, async () => {
    const user = userEvent.setup();
    syncSseConnection(true);
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    const baseMs = Date.parse('2026-01-01T12:00:00Z');
    const initialLogs = Array.from({ length: MAX_LOG_ENTRIES }, (_, i) => ({
      id: i + 1,
      timestamp: new Date(baseMs + i * 1000).toISOString(),
      level: 'INFO',
      scope: 'sync',
      message: `ring-buffer-entry-${i + 1}`,
    }));
    seedSseLogs(initialLogs);

    render(
      <ConfirmProvider>
        <LogsCenterPanel mode="logs" />
      </ConfirmProvider>
    );

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    const firstRow = logRegion.querySelector('[data-index]');
    expect(firstRow).not.toBeNull();
    const timestampSpan = firstRow?.querySelector('span');
    expect(timestampSpan).toHaveClass('text-slate-600', 'dark:text-slate-400');
    expect(timestampSpan).not.toHaveClass('text-slate-500');

    // Switch to chronological order -> enables auto-scroll lock
    await user.click(screen.getByRole('button', { name: /最新在前/ }));
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });

    Object.defineProperty(logRegion, 'scrollHeight', { configurable: true, value: 13000 });
    Object.defineProperty(logRegion, 'clientHeight', { configurable: true, value: 480 });
    Object.defineProperty(logRegion, 'scrollTop', { configurable: true, writable: true, value: 0 });

    // Emit one more event past the cap: ring buffer stays at MAX_LOG_ENTRIES and auto-scroll pins to bottom
    const overflowId = MAX_LOG_ENTRIES + 1;
    act(() => {
      es.emitMessage({
        id: overflowId,
        timestamp: new Date(baseMs + MAX_LOG_ENTRIES * 1000).toISOString(),
        level: 'INFO',
        scope: 'sync',
        message: `ring-buffer-entry-${overflowId}`,
      });
    });

    await waitFor(() => {
      expect(logRegion.scrollTop).toBe(13000);
    });
    expect(screen.getByText(`${MAX_LOG_ENTRIES} 条`)).toBeInTheDocument();
  });
});
