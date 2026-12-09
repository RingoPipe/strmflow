import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { LogsCenterPanel } from './LogsCenterPanel';
import { syncSseConnection } from '../stores/sseLogStore';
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
      <LogsCenterPanel
        mode="logs"
        approvals={[]}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        notify={vi.fn()}
      />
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

    render(
      <LogsCenterPanel
        mode="records"
        approvals={[]}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        notify={vi.fn()}
      />
    );

    const tablist = screen.getByRole('tablist', { name: '执行记录视图' });
    expect(tablist).toBeInTheDocument();

    const batchesTab = screen.getByRole('tab', { name: /执行批次记录/ });
    const mediaTab = screen.getByRole('tab', { name: /媒体增删明细/ });
    expect(batchesTab).toHaveAttribute('aria-selected', 'true');
    expect(mediaTab).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByRole('tabpanel', { name: /执行批次记录/ })).toBeInTheDocument();

    batchesTab.focus();
    await user.keyboard('{ArrowRight}');
    expect(mediaTab).toHaveFocus();
    expect(mediaTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: /媒体增删明细/ })).toBeInTheDocument();
  });
});
