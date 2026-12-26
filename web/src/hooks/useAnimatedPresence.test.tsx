import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS, useAnimatedPresence } from './useAnimatedPresence';

function PresenceHarness({ open, exitDurationMs }: { open: boolean; exitDurationMs?: number }) {
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(open, { exitDurationMs });

  if (!mounted) return null;

  return (
    <div data-testid="surface" data-state={state} onAnimationEnd={onAnimationEnd}>
      <span data-testid="child">content</span>
    </div>
  );
}

describe('useAnimatedPresence', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('stays unmounted while initially closed and mounts immediately on open', () => {
    const { rerender } = render(<PresenceHarness open={false} />);
    expect(screen.queryByTestId('surface')).not.toBeInTheDocument();

    rerender(<PresenceHarness open={true} />);
    const surface = screen.getByTestId('surface');
    expect(surface).toBeInTheDocument();
    expect(surface).toHaveAttribute('data-state', 'open');
  });

  it('holds mounted with data-state="closed" for exitDurationMs then unmounts via fallback timer', () => {
    vi.useFakeTimers();

    const { rerender } = render(<PresenceHarness open={true} />);
    expect(screen.getByTestId('surface')).toHaveAttribute('data-state', 'open');

    rerender(<PresenceHarness open={false} />);
    expect(screen.getByTestId('surface')).toHaveAttribute('data-state', 'closed');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS - 1);
    });
    expect(screen.getByTestId('surface')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(screen.queryByTestId('surface')).not.toBeInTheDocument();
  });

  it('unmounts early on own animationend and ignores bubbled child animationend', () => {
    vi.useFakeTimers();

    const { rerender } = render(<PresenceHarness open={true} />);
    rerender(<PresenceHarness open={false} />);

    fireEvent.animationEnd(screen.getByTestId('child'));
    expect(screen.getByTestId('surface')).toBeInTheDocument();

    fireEvent.animationEnd(screen.getByTestId('surface'));
    expect(screen.queryByTestId('surface')).not.toBeInTheDocument();
  });

  it('bypasses exit delay and unmounts immediately when prefers-reduced-motion: reduce matches', () => {
    vi.useFakeTimers();
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(prefers-reduced-motion: reduce)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const { rerender } = render(<PresenceHarness open={true} />);
      expect(screen.getByTestId('surface')).toBeInTheDocument();

      rerender(<PresenceHarness open={false} />);
      expect(screen.queryByTestId('surface')).not.toBeInTheDocument();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it('cancels pending unmount when reopened before exit duration finishes', () => {
    vi.useFakeTimers();

    const { rerender } = render(<PresenceHarness open={true} />);
    rerender(<PresenceHarness open={false} />);

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS / 2);
    });
    expect(screen.getByTestId('surface')).toHaveAttribute('data-state', 'closed');

    rerender(<PresenceHarness open={true} />);
    expect(screen.getByTestId('surface')).toHaveAttribute('data-state', 'open');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS * 2);
    });
    expect(screen.getByTestId('surface')).toBeInTheDocument();
    expect(screen.getByTestId('surface')).toHaveAttribute('data-state', 'open');
  });

  it('unmounts immediately without scheduling a timer when exitDurationMs is 0 or NaN', () => {
    vi.useFakeTimers();

    const { rerender } = render(<PresenceHarness open={true} exitDurationMs={0} />);
    rerender(<PresenceHarness open={false} exitDurationMs={0} />);
    expect(screen.queryByTestId('surface')).not.toBeInTheDocument();
    expect(vi.getTimerCount()).toBe(0);

    rerender(<PresenceHarness open={true} exitDurationMs={Number.NaN} />);
    expect(screen.getByTestId('surface')).toBeInTheDocument();
    rerender(<PresenceHarness open={false} exitDurationMs={Number.NaN} />);
    expect(screen.queryByTestId('surface')).not.toBeInTheDocument();
    expect(vi.getTimerCount()).toBe(0);
  });
});
