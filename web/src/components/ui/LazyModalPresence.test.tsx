import { useState } from 'react';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { LazyModalPresence } from './LazyModalPresence';

function StatefulCounter({ label, open }: { label: string; open: boolean }) {
  const [count, setCount] = useState(0);
  return (
    <div data-testid="modal-content" data-open={String(open)}>
      <span>{label}</span>
      <button type="button" onClick={() => setCount((c) => c + 1)}>
        计数: {count}
      </button>
    </div>
  );
}

describe('LazyModalPresence', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('supports boolean mode with plain ReactNode and render-function children, remounting fresh state on reopen', async () => {
    const user = userEvent.setup();

    const { rerender } = render(
      <LazyModalPresence open={false} exitDurationMs={0}>
        <div>静态子节点</div>
      </LazyModalPresence>
    );
    expect(screen.queryByText('静态子节点')).not.toBeInTheDocument();

    rerender(
      <LazyModalPresence open exitDurationMs={0}>
        <div>静态子节点</div>
      </LazyModalPresence>
    );
    expect(screen.getByText('静态子节点')).toBeInTheDocument();

    rerender(
      <LazyModalPresence open exitDurationMs={0}>
        {(isOpen) => <StatefulCounter label="布尔弹窗" open={isOpen} />}
      </LazyModalPresence>
    );
    await user.click(screen.getByRole('button', { name: '计数: 0' }));
    expect(screen.getByRole('button', { name: '计数: 1' })).toBeInTheDocument();

    rerender(
      <LazyModalPresence open={false} exitDurationMs={0}>
        {(isOpen) => <StatefulCounter label="布尔弹窗" open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.queryByTestId('modal-content')).not.toBeInTheDocument();

    rerender(
      <LazyModalPresence open exitDurationMs={0}>
        {(isOpen) => <StatefulCounter label="布尔弹窗" open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.getByRole('button', { name: '计数: 0' })).toBeInTheDocument();
  });

  it('supports data mode with explicit open prop, retains cached data during exit, and unmounts after exitDurationMs', () => {
    vi.useFakeTimers();

    const { rerender } = render(
      <LazyModalPresence<{ id: number; name: string }> data={null}>
        {(item, isOpen) => <StatefulCounter label={`${item.id}:${item.name}`} open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.queryByTestId('modal-content')).not.toBeInTheDocument();

    rerender(
      <LazyModalPresence data={{ id: 7, name: '主账号' }} open={false}>
        {(item, isOpen) => <StatefulCounter label={`${item.id}:${item.name}`} open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.queryByTestId('modal-content')).not.toBeInTheDocument();

    rerender(
      <LazyModalPresence data={{ id: 7, name: '主账号' }} open exitDurationMs={120}>
        {(item, isOpen) => <StatefulCounter label={`${item.id}:${item.name}`} open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.getByTestId('modal-content')).toHaveAttribute('data-open', 'true');
    expect(screen.getByText('7:主账号')).toBeInTheDocument();

    rerender(
      <LazyModalPresence<{ id: number; name: string }> data={null} open exitDurationMs={120}>
        {(item, isOpen) => <StatefulCounter label={`${item.id}:${item.name}`} open={isOpen} />}
      </LazyModalPresence>
    );
    expect(screen.getByTestId('modal-content')).toHaveAttribute('data-open', 'false');
    expect(screen.getByText('7:主账号')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(119);
    });
    expect(screen.getByTestId('modal-content')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(screen.queryByTestId('modal-content')).not.toBeInTheDocument();
  });

  it('uses default MODAL_EXIT_DURATION_MS when exitDurationMs is omitted', () => {
    vi.useFakeTimers();

    const { rerender } = render(
      <LazyModalPresence open>
        {(isOpen) => <div data-testid="default-exit" data-open={String(isOpen)} />}
      </LazyModalPresence>
    );
    expect(screen.getByTestId('default-exit')).toHaveAttribute('data-open', 'true');

    rerender(
      <LazyModalPresence open={false}>
        {(isOpen) => <div data-testid="default-exit" data-open={String(isOpen)} />}
      </LazyModalPresence>
    );
    expect(screen.getByTestId('default-exit')).toHaveAttribute('data-open', 'false');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(screen.queryByTestId('default-exit')).not.toBeInTheDocument();
  });
});
