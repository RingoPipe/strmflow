import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  LiveLogsToolbar,
  type LiveLogsToolbarActions,
  type LiveLogsToolbarState,
} from './LiveLogsToolbar';

type FlatToolbarOverrides = Partial<LiveLogsToolbarState & LiveLogsToolbarActions>;

function buildToolbarProps(overrides: FlatToolbarOverrides = {}) {
  const actions: LiveLogsToolbarActions = {
    onLevelChange: overrides.onLevelChange ?? vi.fn(),
    onKeywordChange: overrides.onKeywordChange ?? vi.fn(),
    onToggleSortOrder: overrides.onToggleSortOrder ?? vi.fn(),
    onToggleAutoScrollLock: overrides.onToggleAutoScrollLock ?? vi.fn(),
    onTogglePause: overrides.onTogglePause ?? vi.fn(),
    onCopyVisible: overrides.onCopyVisible ?? vi.fn(),
    onExportLogs: overrides.onExportLogs ?? vi.fn(),
    onClearBuffer: overrides.onClearBuffer ?? vi.fn(),
    onReconnect: overrides.onReconnect,
    onChangeRuntimeLogLevel: overrides.onChangeRuntimeLogLevel,
  };
  const state: LiveLogsToolbarState = {
    count: overrides.count ?? 10,
    level: overrides.level ?? 'ALL',
    keyword: overrides.keyword ?? '',
    newestFirst: overrides.newestFirst ?? true,
    autoScrollLock: overrides.autoScrollLock ?? false,
    paused: overrides.paused ?? false,
    pausedDelta: overrides.pausedDelta ?? 0,
    sseStatus: overrides.sseStatus,
    logLevelStatus: overrides.logLevelStatus,
    logLevelBusy: overrides.logLevelBusy,
  };
  return { state, actions };
}

function renderToolbar(overrides: FlatToolbarOverrides = {}) {
  const { state, actions } = buildToolbarProps(overrides);
  const view = render(<LiveLogsToolbar state={state} actions={actions} />);
  return {
    ...view,
    ...actions,
    rerenderWith: (next: FlatToolbarOverrides) => {
      const nextProps = buildToolbarProps(next);
      view.rerender(<LiveLogsToolbar state={nextProps.state} actions={nextProps.actions} />);
    },
  };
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

    expect(screen.getByRole('heading', { level: 1, name: '运行日志' })).toBeInTheDocument();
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
    const { container, rerenderWith } = renderToolbar({
      sseStatus: 'connected',
      onReconnect,
    });

    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /重新连接/ })).not.toBeInTheDocument();

    rerenderWith({ sseStatus: 'reconnecting', onReconnect });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(screen.getByRole('button', { name: /重新连接/ })).toHaveAttribute('aria-busy', 'true');

    rerenderWith({ sseStatus: 'disconnected', onReconnect });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(screen.getByRole('button', { name: /重新连接/ })).not.toHaveAttribute('aria-busy');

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
    const { rerenderWith } = renderToolbar({
      logLevelStatus: { configured_level: 'info', effective_level: 'info', overridden: false },
      onChangeRuntimeLogLevel,
    });

    const debugBtn = screen.getByRole('button', { name: /Debug 模式/ });
    expect(debugBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(debugBtn);
    expect(onChangeRuntimeLogLevel).toHaveBeenCalledWith('debug');

    rerenderWith({
      count: 5,
      level: 'DEBUG',
      logLevelStatus: { configured_level: 'debug', effective_level: 'debug', overridden: false },
      logLevelBusy: true,
      onChangeRuntimeLogLevel,
    });
    const busyBtn = screen.getByRole('button', { name: /Debug 已开/ });
    expect(busyBtn).toHaveAttribute('aria-busy', 'true');
    expect(busyBtn).toBeDisabled();

    rerenderWith({
      count: 5,
      level: 'DEBUG',
      logLevelStatus: { configured_level: 'debug', effective_level: 'debug', overridden: false },
      onChangeRuntimeLogLevel,
    });
    const activeBtn = screen.getByRole('button', { name: /Debug 已开/ });
    expect(activeBtn).toHaveAttribute('aria-pressed', 'true');
    await user.click(activeBtn);
    expect(onChangeRuntimeLogLevel).toHaveBeenCalledWith('info');

    rerenderWith({
      count: 5,
      level: 'ALL',
      logLevelStatus: { configured_level: 'info', effective_level: 'quiet', overridden: true },
      onChangeRuntimeLogLevel,
    });
    expect(screen.getByRole('button', { name: /CLI: quiet/ })).toBeDisabled();
  });

  it('opens the mobile overflow menu, invokes actions, preserves focus ring and highlight styles, and passes axe', async () => {
    const user = userEvent.setup();
    const { container, onCopyVisible, onExportLogs, onClearBuffer } = renderToolbar({ count: 12 });

    const trigger = screen.getByRole('button', { name: '更多日志操作' });
    expect(trigger).toHaveClass('max-lg:h-11', 'max-lg:w-11', 'lg:h-8', 'lg:w-8');

    await user.click(trigger);

    const menu = screen.getByRole('menu');
    const copyItem = screen.getByRole('menuitem', { name: '复制可见日志' });
    const exportItem = screen.getByRole('menuitem', { name: '导出 .log' });
    const clearItem = screen.getByRole('menuitem', { name: '清空缓冲' });

    for (const item of [copyItem, exportItem, clearItem]) {
      expect(item).not.toHaveClass('outline-none');
      expect(item).not.toHaveClass('focus:outline-none');
      expect(item).toHaveClass('focus-visible:outline-offset-[-2px]');
      expect(item).toHaveClass('max-lg:min-h-[44px]');
    }
    expect(copyItem).toHaveFocus();
    expect(copyItem).toHaveClass(
      'data-[highlighted]:bg-surface-info',
      'data-[highlighted]:text-ink-info'
    );
    expect(copyItem).not.toHaveClass('focus-visible:outline-focus-ring-danger');
    expect(exportItem).toHaveClass(
      'data-[highlighted]:bg-surface-info',
      'data-[highlighted]:text-ink-info'
    );
    expect(exportItem).not.toHaveClass('focus-visible:outline-focus-ring-danger');
    expect(clearItem).toHaveClass(
      'data-[highlighted]:bg-surface-danger',
      'focus-visible:outline-focus-ring-danger'
    );

    await user.keyboard('{ArrowDown}');
    expect(exportItem).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(clearItem).toHaveFocus();
    await user.keyboard('{ArrowUp}{ArrowUp}');
    expect(copyItem).toHaveFocus();

    const toolbarAxe = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(toolbarAxe.violations).toEqual([]);

    const menuAxe = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(menuAxe.violations).toEqual([]);

    await user.click(copyItem);
    expect(onCopyVisible).toHaveBeenCalledTimes(1);

    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: '导出 .log' }));
    expect(onExportLogs).toHaveBeenCalledTimes(1);

    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: '清空缓冲' }));
    expect(onClearBuffer).toHaveBeenCalledTimes(1);
  });

  it('disables copy and export items in the mobile overflow menu when count is 0 while keeping clear buffer enabled', async () => {
    const user = userEvent.setup();
    const { onCopyVisible, onExportLogs, onClearBuffer } = renderToolbar({ count: 0 });

    await user.click(screen.getByRole('button', { name: '更多日志操作' }));

    const copyItem = screen.getByRole('menuitem', { name: '复制可见日志' });
    const exportItem = screen.getByRole('menuitem', { name: '导出 .log' });
    const clearItem = screen.getByRole('menuitem', { name: '清空缓冲' });

    expect(copyItem).toHaveAttribute('aria-disabled', 'true');
    expect(copyItem).toHaveClass('data-[disabled]:opacity-40');
    expect(exportItem).toHaveAttribute('aria-disabled', 'true');
    expect(exportItem).toHaveClass('data-[disabled]:opacity-40');

    await user.click(copyItem);
    await user.click(exportItem);
    expect(onCopyVisible).not.toHaveBeenCalled();
    expect(onExportLogs).not.toHaveBeenCalled();

    await user.click(clearItem);
    expect(onClearBuffer).toHaveBeenCalledTimes(1);
  });

  it('applies flex-wrap to Row 1 groups during disconnected SSE states and 44px mobile touch target classes to toolbar controls', () => {
    renderToolbar({
      newestFirst: false,
      autoScrollLock: true,
      paused: true,
      pausedDelta: 3,
      sseStatus: 'disconnected',
      onReconnect: vi.fn(),
      logLevelStatus: { configured_level: 'debug', effective_level: 'debug', overridden: false },
      onChangeRuntimeLogLevel: vi.fn(),
    });

    const heading = screen.getByRole('heading', { level: 1, name: '运行日志' });
    expect(heading.parentElement).toHaveClass('flex-wrap');

    const reconnectBtn = screen.getByRole('button', { name: /重新连接/ });
    expect(reconnectBtn.parentElement).toHaveClass('flex-wrap');
    expect(reconnectBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');

    const sortBtn = screen.getByRole('button', { name: /最早在前/ });
    expect(sortBtn.parentElement).toHaveClass('flex-wrap');
    expect(sortBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');

    const lockBtn = screen.getByRole('button', { name: /锁定滚动/ });
    expect(lockBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');

    const pauseBtn = screen.getByRole('button', { name: /继续/ });
    expect(pauseBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');

    const debugBtn = screen.getByRole('button', { name: /Debug 已开/ });
    expect(debugBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');

    const levelSelect = screen.getByLabelText('按日志级别筛选');
    expect(levelSelect).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]');

    const searchInput = screen.getByLabelText('筛选模块或关键字');
    expect(searchInput.parentElement).toHaveClass(
      'lg:[&_input]:h-8',
      '[&_input]:max-lg:min-h-[44px]'
    );
  });
});
