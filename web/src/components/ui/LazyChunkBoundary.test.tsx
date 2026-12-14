import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from './LazyChunkBoundary';

describe('LazyChunkBoundary', () => {
  it('renders accessible loading fallback while chunk is pending and passes axe checks', async () => {
    const pendingLoader = createRetryableLazy<React.ComponentType>(() => new Promise(() => {}));

    const { container } = render(
      <LazyChunkBoundary
        loader={pendingLoader}
        label="号池与调度"
        fallback={
          <div role="status" aria-busy="true" aria-label="加载中">
            加载骨架
          </div>
        }
        render={(Comp) => <Comp />}
      />
    );

    const status = screen.getByRole('status', { name: '加载中' });
    expect(status).toHaveAttribute('aria-busy', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('catches chunk failure locally, preserves parent state, passes axe checks, and recovers on retry', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    try {
      const loaderFn = vi
        .fn<() => Promise<{ default: React.ComponentType }>>()
        .mockRejectedValueOnce(new Error('Failed to fetch dynamically imported module: PoolTab.js'))
        .mockResolvedValueOnce({
          default: function RecoveredSubTab() {
            return <div data-testid="recovered-subtab">号池视图已就绪</div>;
          },
        });
      const retryable = createRetryableLazy(loaderFn);

      function ParentPanel() {
        const [draft, setDraft] = useState('保留草稿');
        return (
          <div>
            <input
              aria-label="父面板筛选"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <LazyChunkBoundary
              loader={retryable}
              label="号池与调度"
              fallback={
                <div role="status" aria-busy="true" aria-label="加载中">
                  loading
                </div>
              }
              render={(SubTab) => <SubTab />}
            />
          </div>
        );
      }

      const { container } = render(<ParentPanel />);
      await user.type(screen.getByLabelText('父面板筛选'), '-已编辑');

      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent('号池与调度 加载失败');
      expect(alert).toHaveTextContent('Failed to fetch dynamically imported module: PoolTab.js');
      expect(screen.getByLabelText('父面板筛选')).toHaveValue('保留草稿-已编辑');
      expect(loaderFn).toHaveBeenCalledTimes(1);

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-subtab')).toBeInTheDocument();
      expect(screen.getByLabelText('父面板筛选')).toHaveValue('保留草稿-已编辑');
      expect(loaderFn).toHaveBeenCalledTimes(2);
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it('automatically resets local error state when resetKey changes', async () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    try {
      const loaderFn = vi
        .fn<() => Promise<{ default: React.ComponentType }>>()
        .mockRejectedValueOnce(new Error('Chunk load timeout'))
        .mockResolvedValueOnce({
          default: function ReadyTab() {
            return <div data-testid="ready-after-reset">Loaded</div>;
          },
        });
      const retryable = createRetryableLazy(loaderFn);

      const { rerender } = render(
        <LazyChunkBoundary
          loader={retryable}
          label="全自动 SA 向导"
          resetKey="auto_sa"
          fallback={<div role="status" aria-busy="true" aria-label="加载中" />}
          render={(Comp) => <Comp />}
        />
      );

      expect(await screen.findByRole('alert')).toHaveTextContent('全自动 SA 向导 加载失败');

      rerender(
        <LazyChunkBoundary
          loader={retryable}
          label="全自动 SA 向导"
          resetKey="auto_sa_next"
          fallback={<div role="status" aria-busy="true" aria-label="加载中" />}
          render={(Comp) => <Comp />}
        />
      );

      expect(await screen.findByTestId('ready-after-reset')).toBeInTheDocument();
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });
});
