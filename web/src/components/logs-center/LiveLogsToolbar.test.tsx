import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { LiveLogsToolbar } from './LiveLogsToolbar';

function renderToolbar(overrides: Partial<React.ComponentProps<typeof LiveLogsToolbar>> = {}) {
  const callbacks = {
    onLevelChange: vi.fn(),
    onKeywordChange: vi.fn(),
    onToggleSortOrder: vi.fn(),
    onToggleAutoScrollLock: vi.fn(),
    onTogglePause: vi.fn(),
    onCopyVisible: vi.fn(),
    onExportLogs: vi.fn(),
    onClearBuffer: vi.fn(),
  };

  const view = render(
    <LiveLogsToolbar
      count={10}
      level="ALL"
      keyword=""
      newestFirst={true}
      autoScrollLock={false}
      paused={false}
      pausedDelta={0}
      {...callbacks}
      {...overrides}
    />
  );

  return { ...view, ...callbacks };
}

describe('LiveLogsToolbar', () => {
  it('renders title, count, filters, and invokes action callbacks', async () => {
    const user = userEvent.setup();
    const {
      container,
      onLevelChange,
      onKeywordChange,
      onToggleSortOrder,
      onTogglePause,
      onCopyVisible,
      onExportLogs,
      onClearBuffer,
    } = renderToolbar();

    expect(screen.getByRole('heading', { level: 2, name: '运行日志' })).toBeInTheDocument();
    expect(screen.getByText('10 条')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /锁定滚动/ })).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('按日志级别筛选'), 'WARN');
    expect(onLevelChange).toHaveBeenCalledWith('WARN');

    await user.type(screen.getByLabelText('筛选模块或关键字'), 'sync');
    expect(onKeywordChange).toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: /最新在前/ }));
    expect(onToggleSortOrder).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /暂停/ }));
    expect(onTogglePause).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /复制/ }));
    expect(onCopyVisible).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /导出 \.log/ }));
    expect(onExportLogs).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /清空缓冲/ }));
    expect(onClearBuffer).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('shows auto-scroll lock in chronological mode, paused delta badge, and disables copy/export when count is 0', async () => {
    const user = userEvent.setup();
    const { onToggleAutoScrollLock } = renderToolbar({
      count: 0,
      newestFirst: false,
      autoScrollLock: true,
      paused: true,
      pausedDelta: 7,
    });

    expect(screen.getByRole('button', { name: /最早在前/ })).toBeInTheDocument();

    const lockBtn = screen.getByRole('button', { name: /锁定滚动/ });
    expect(lockBtn).toHaveAttribute('aria-pressed', 'true');
    await user.click(lockBtn);
    expect(onToggleAutoScrollLock).toHaveBeenCalledTimes(1);

    expect(screen.getByRole('button', { name: /继续/ })).toBeInTheDocument();
    expect(screen.getByText('+7')).toBeInTheDocument();

    expect(screen.getByRole('button', { name: /复制/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /导出 \.log/ })).toBeDisabled();
  });

  it('shows SSE status badge and manual reconnect control when disconnected or reconnecting with zero axe violations', async () => {
    const user = userEvent.setup();
    const onReconnect = vi.fn();
    const { container, rerender } = renderToolbar({
      sseStatus: 'connected',
      onReconnect,
    });

    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /重新连接/ })).not.toBeInTheDocument();

    rerender(
      <LiveLogsToolbar
        count={10}
        level="ALL"
        keyword=""
        newestFirst={true}
        autoScrollLock={false}
        paused={false}
        pausedDelta={0}
        sseStatus="reconnecting"
        onReconnect={onReconnect}
        onLevelChange={vi.fn()}
        onKeywordChange={vi.fn()}
        onToggleSortOrder={vi.fn()}
        onToggleAutoScrollLock={vi.fn()}
        onTogglePause={vi.fn()}
        onCopyVisible={vi.fn()}
        onExportLogs={vi.fn()}
        onClearBuffer={vi.fn()}
      />
    );
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(screen.getByRole('button', { name: /重新连接/ })).toBeInTheDocument();

    rerender(
      <LiveLogsToolbar
        count={10}
        level="ALL"
        keyword=""
        newestFirst={true}
        autoScrollLock={false}
        paused={false}
        pausedDelta={0}
        sseStatus="disconnected"
        onReconnect={onReconnect}
        onLevelChange={vi.fn()}
        onKeywordChange={vi.fn()}
        onToggleSortOrder={vi.fn()}
        onToggleAutoScrollLock={vi.fn()}
        onTogglePause={vi.fn()}
        onCopyVisible={vi.fn()}
        onExportLogs={vi.fn()}
        onClearBuffer={vi.fn()}
      />
    );
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');

    await user.click(screen.getByRole('button', { name: /重新连接/ }));
    expect(onReconnect).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('toggles runtime Debug log level and respects CLI override lock', async () => {
    const user = userEvent.setup();
    const onChangeRuntimeLogLevel = vi.fn();
    const { rerender } = renderToolbar({
      logLevelStatus: { configured_level: 'info', effective_level: 'info', overridden: false },
      onChangeRuntimeLogLevel,
    });

    const debugBtn = screen.getByRole('button', { name: /Debug 模式/ });
    expect(debugBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(debugBtn);
    expect(onChangeRuntimeLogLevel).toHaveBeenCalledWith('debug');

    rerender(
      <LiveLogsToolbar
        count={5}
        level="DEBUG"
        keyword=""
        newestFirst={true}
        autoScrollLock={false}
        paused={false}
        pausedDelta={0}
        logLevelStatus={{ configured_level: 'debug', effective_level: 'debug', overridden: false }}
        onChangeRuntimeLogLevel={onChangeRuntimeLogLevel}
        onLevelChange={vi.fn()}
        onKeywordChange={vi.fn()}
        onToggleSortOrder={vi.fn()}
        onToggleAutoScrollLock={vi.fn()}
        onTogglePause={vi.fn()}
        onCopyVisible={vi.fn()}
        onExportLogs={vi.fn()}
        onClearBuffer={vi.fn()}
      />
    );
    const activeBtn = screen.getByRole('button', { name: /Debug 已开/ });
    expect(activeBtn).toHaveAttribute('aria-pressed', 'true');
    await user.click(activeBtn);
    expect(onChangeRuntimeLogLevel).toHaveBeenCalledWith('info');

    rerender(
      <LiveLogsToolbar
        count={5}
        level="ALL"
        keyword=""
        newestFirst={true}
        autoScrollLock={false}
        paused={false}
        pausedDelta={0}
        logLevelStatus={{ configured_level: 'info', effective_level: 'quiet', overridden: true }}
        onChangeRuntimeLogLevel={onChangeRuntimeLogLevel}
        onLevelChange={vi.fn()}
        onKeywordChange={vi.fn()}
        onToggleSortOrder={vi.fn()}
        onToggleAutoScrollLock={vi.fn()}
        onTogglePause={vi.fn()}
        onCopyVisible={vi.fn()}
        onExportLogs={vi.fn()}
        onClearBuffer={vi.fn()}
      />
    );
    expect(screen.getByRole('button', { name: /CLI: quiet/ })).toBeDisabled();
  });
});
