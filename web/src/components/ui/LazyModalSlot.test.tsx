import { useState } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from './LazyModalSlot';
import { Modal } from './Modal';

describe('LazyModalSlot', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('delays the loading modal shell by 150ms to avoid flicker and allows dismissal via Close, Escape, and backdrop before resolution', async () => {
    vi.useFakeTimers();
    const onClose = vi.fn();
    const pendingLoader = createRetryableLazy<React.ComponentType<{ open: boolean }>>(
      () => new Promise(() => {})
    );

    render(
      <div>
        <div data-testid="outside-backdrop-target">外部区域</div>
        <LazyModalSlot
          loader={pendingLoader}
          open
          label="编辑账号"
          onClose={onClose}
          render={(Comp) => <Comp open />}
        />
      </div>
    );

    // Before 150ms elapses, no loading dialog should flicker into view
    act(() => {
      vi.advanceTimersByTime(149);
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    // At 150ms, the accessible loading shell appears
    act(() => {
      vi.advanceTimersByTime(1);
    });
    const dialog = screen.getByRole('dialog', { name: '正在加载 编辑账号' });
    expect(dialog).toBeInTheDocument();
    const status = screen.getByRole('status', { name: '正在加载 编辑账号' });
    expect(status).toHaveAttribute('aria-busy', 'true');

    // Dismiss via Close button
    fireEvent.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);

    // Dismiss via Escape key
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(2);

    // Allow Radix DismissableLayer's setTimeout(..., 0) pointerdown listener to attach
    act(() => {
      vi.advanceTimersByTime(0);
    });
    fireEvent.pointerDown(screen.getByTestId('outside-backdrop-target'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it('passes axe-core checks on the pending modal loading shell', async () => {
    const pendingLoader = createRetryableLazy<React.ComponentType<{ open: boolean }>>(
      () => new Promise(() => {})
    );

    render(
      <LazyModalSlot
        loader={pendingLoader}
        open
        label="同步到本地"
        loadingDelayMs={0}
        onClose={vi.fn()}
        render={(Comp) => <Comp open />}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '正在加载 同步到本地' });
    expect(screen.getByRole('status', { name: '正在加载 同步到本地' })).toHaveAttribute(
      'aria-busy',
      'true'
    );

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('catches modal chunk rejection locally, preserves parent state, passes axe checks, and recovers on retry', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    try {
      const loaderFn = vi
        .fn<
          () => Promise<{ default: React.ComponentType<{ open: boolean; onClose: () => void }> }>
        >()
        .mockRejectedValueOnce(
          new Error('Failed to fetch dynamically imported module: EditAccountModal.js')
        )
        .mockResolvedValueOnce({
          default: function RecoveredModal({
            open,
            onClose,
          }: {
            open: boolean;
            onClose: () => void;
          }) {
            return (
              <Modal open={open} title="编辑账号 - 主媒体库" onClose={onClose}>
                <div data-testid="recovered-modal-body">账号编辑表单</div>
              </Modal>
            );
          },
        });
      const retryable = createRetryableLazy(loaderFn);

      function Harness() {
        const [filterText, setFilterText] = useState('media.primary');
        const [open, setOpen] = useState(true);
        return (
          <div>
            <input
              aria-label="筛选账号"
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
            />
            <LazyModalSlot
              loader={retryable}
              open={open}
              label="编辑账号"
              contextDescription="当前账号列表与筛选状态已保留"
              onClose={() => setOpen(false)}
              render={(Comp) => <Comp open={open} onClose={() => setOpen(false)} />}
            />
          </div>
        );
      }

      render(<Harness />);

      const dialog = await screen.findByRole('dialog', { name: '编辑账号 加载失败' });
      const alert = screen.getByRole('alert');
      expect(alert).toHaveTextContent('该窗口模块加载失败，当前账号列表与筛选状态已保留。');
      expect(alert).toHaveTextContent(
        'Failed to fetch dynamically imported module: EditAccountModal.js'
      );
      expect(loaderFn).toHaveBeenCalledTimes(1);

      const results = await axe.run(dialog, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-modal-body')).toBeInTheDocument();
      expect(loaderFn).toHaveBeenCalledTimes(2);

      // Close recovered modal and verify parent filter state stayed intact throughout
      await user.keyboard('{Escape}');
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(screen.getByLabelText('筛选账号')).toHaveValue('media.primary');
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it('dismisses error modal on Escape/Close without refetching and resets error state when reopened', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    try {
      const loaderFn = vi
        .fn<
          () => Promise<{ default: React.ComponentType<{ open: boolean; onClose: () => void }> }>
        >()
        .mockRejectedValueOnce(new Error('Network offline'))
        .mockResolvedValueOnce({
          default: function ReopenedModal({
            open,
            onClose,
          }: {
            open: boolean;
            onClose: () => void;
          }) {
            return (
              <Modal open={open} title="批量重命名" onClose={onClose}>
                <div data-testid="reopened-modal-content">已恢复</div>
              </Modal>
            );
          },
        });
      const retryable = createRetryableLazy(loaderFn);

      function ReopenHarness() {
        const [open, setOpen] = useState(true);
        return (
          <div>
            <button type="button" onClick={() => setOpen(true)}>
              重新打开
            </button>
            <LazyModalSlot
              loader={retryable}
              open={open}
              label="智能批量重命名"
              onClose={() => setOpen(false)}
              render={(Comp) => <Comp open={open} onClose={() => setOpen(false)} />}
            />
          </div>
        );
      }

      render(<ReopenHarness />);

      expect(
        await screen.findByRole('dialog', { name: '智能批量重命名 加载失败' })
      ).toBeInTheDocument();
      expect(loaderFn).toHaveBeenCalledTimes(1);

      // Dismiss via Escape: dialog closes and no spurious refetch occurs while closed
      await user.keyboard('{Escape}');
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(loaderFn).toHaveBeenCalledTimes(1);

      // Reopen: local error state resets automatically and loads fresh chunk
      await user.click(screen.getByRole('button', { name: '重新打开' }));
      expect(await screen.findByTestId('reopened-modal-content')).toBeInTheDocument();
      expect(loaderFn).toHaveBeenCalledTimes(2);
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it('shows loading shell immediately for non-finite loadingDelayMs and clears pending delay timer on unmount', () => {
    vi.useFakeTimers();
    const clearTimeoutSpy = vi.spyOn(window, 'clearTimeout');
    const pendingLoader = createRetryableLazy<React.ComponentType<{ open: boolean }>>(
      () => new Promise(() => {})
    );

    const { unmount } = render(
      <LazyModalSlot
        loader={pendingLoader}
        open
        label="导入配置"
        loadingDelayMs={Number.NaN}
        onClose={vi.fn()}
        render={(Comp) => <Comp open />}
      />
    );
    expect(screen.getByRole('dialog', { name: '正在加载 导入配置' })).toBeInTheDocument();
    unmount();

    const delayed = render(
      <LazyModalSlot
        loader={pendingLoader}
        open
        label="延迟清理"
        loadingDelayMs={250}
        onClose={vi.fn()}
        render={(Comp) => <Comp open />}
      />
    );
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    delayed.unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    clearTimeoutSpy.mockRestore();
  });
});
