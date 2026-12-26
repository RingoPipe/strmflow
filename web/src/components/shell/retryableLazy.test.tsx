import { Suspense, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PanelErrorBoundary } from './PanelErrorBoundary';
import { createRetryableLazy } from './retryableLazy';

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
});
