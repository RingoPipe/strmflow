import { Suspense, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PanelErrorBoundary } from './PanelErrorBoundary';
import { createRetryableLazy, isChunkLoadError } from './retryableLazy';

describe('createRetryableLazy', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('returns the same lazy component reference until reset is called', () => {
    const loader = vi.fn(() =>
      Promise.resolve({
        default: function Demo({ label }: { label: string }) {
          return <div>{label}</div>;
        },
      })
    );

    const retryable = createRetryableLazy(loader);
    const first = retryable.getComponent();
    expect(retryable.getComponent()).toBe(first);

    retryable.reset();
    const second = retryable.getComponent();
    expect(second).not.toBe(first);
    expect(retryable.getComponent()).toBe(second);
  });

  it('re-invokes the dynamic loader after reset and forwards typed props', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    function LoadedView({ title }: { title: string }) {
      return <div data-testid="loaded-view">{title}</div>;
    }

    const loader = vi
      .fn<() => Promise<{ default: typeof LoadedView }>>()
      .mockRejectedValueOnce(new Error('network chunk failure'))
      .mockResolvedValueOnce({ default: LoadedView });

    const retryable = createRetryableLazy(loader);

    function Harness() {
      const [attempt, setAttempt] = useState(0);
      const Component = retryable.getComponent();

      return (
        <PanelErrorBoundary
          activeTab="storage"
          panelLabel="挂载与缓存"
          onRetry={() => {
            retryable.reset();
            setAttempt((n) => n + 1);
          }}
          onGoDashboard={vi.fn()}
        >
          <Suspense fallback={<div>loading</div>}>
            <div key={attempt}>
              <Component title="Chunk Recovered" />
            </div>
          </Suspense>
        </PanelErrorBoundary>
      );
    }

    render(<Harness />);

    expect(await screen.findByText('network chunk failure')).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(await screen.findByTestId('loaded-view')).toHaveTextContent('Chunk Recovered');
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('classifies chunk-load errors and supports bounded auto-retry with optional delay', async () => {
    const chunkErr = new Error('Chunk failed');
    chunkErr.name = 'ChunkLoadError';
    expect(isChunkLoadError(chunkErr)).toBe(true);
    expect(isChunkLoadError(new TypeError('Failed to fetch dynamically imported module'))).toBe(
      true
    );
    expect(isChunkLoadError(new Error('network timeout'))).toBe(false);
    expect(isChunkLoadError('not an error')).toBe(false);

    function AutoRecovered() {
      return <div data-testid="auto-recovered">Auto OK</div>;
    }

    const loader = vi
      .fn<() => Promise<{ default: typeof AutoRecovered }>>()
      .mockRejectedValueOnce(new TypeError('Failed to fetch dynamically imported module'))
      .mockResolvedValueOnce({ default: AutoRecovered });

    const retryable = createRetryableLazy(loader, { maxAutoRetries: 1, retryDelayMs: 5 });
    const Component = retryable.getComponent();

    render(
      <Suspense fallback={<div>loading</div>}>
        <Component />
      </Suspense>
    );

    expect(await screen.findByTestId('auto-recovered')).toHaveTextContent('Auto OK');
    expect(loader).toHaveBeenCalledTimes(2);
    expect(retryable.getFailureCount()).toBe(0);
    expect(retryable.canRetry()).toBe(true);
  });

  it('rejects malformed modules, catches sync throws, and enforces maxRetries without infinite loops', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    let callCount = 0;
    const loader = vi.fn(() => {
      callCount += 1;
      if (callCount === 1) {
        return Promise.resolve({} as { default: React.ComponentType });
      }
      throw new Error('sync loader crash');
    });

    const retryable = createRetryableLazy(loader, { maxRetries: 2 });

    function Harness() {
      const [attempt, setAttempt] = useState(0);
      const Component = retryable.getComponent();

      return (
        <PanelErrorBoundary
          activeTab="storage"
          panelLabel="挂载与缓存"
          onRetry={() => {
            retryable.reset();
            setAttempt((n) => n + 1);
          }}
          onGoDashboard={vi.fn()}
        >
          <Suspense fallback={<div>loading</div>}>
            <div key={attempt}>
              <Component />
            </div>
          </Suspense>
        </PanelErrorBoundary>
      );
    }

    render(<Harness />);

    expect(await screen.findByText('模块加载结果无效，请刷新页面后重试')).toBeInTheDocument();
    expect(retryable.getFailureCount()).toBe(1);
    expect(retryable.canRetry()).toBe(true);

    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(await screen.findByText('sync loader crash')).toBeInTheDocument();
    expect(retryable.getFailureCount()).toBe(2);
    expect(retryable.canRetry()).toBe(false);

    // Third attempt hits retry cap without invoking loader again.
    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(await screen.findByText('模块多次加载失败，请刷新页面后重试')).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(2);
  });
});
