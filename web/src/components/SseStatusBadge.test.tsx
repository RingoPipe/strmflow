import { act, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { syncSseConnection } from '../stores/sseLogStore';
import { MockEventSource } from '../test/setup';
import { SseStatusBadge } from './SseStatusBadge';

describe('SseStatusBadge', () => {
  it('renders tri-state labels and icons across disconnected, reconnecting, and connected transitions', async () => {
    const { container } = render(<SseStatusBadge />);

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveAttribute('aria-atomic', 'true');
    expect(status).toHaveTextContent('SSE 已断开');
    expect(container.querySelector('[data-status-icon="disconnected"]')).not.toBeNull();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();

    act(() => {
      syncSseConnection(true);
    });
    expect(MockEventSource.instances).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(container.querySelector('[data-status-icon="reconnecting"]')).not.toBeNull();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();

    act(() => {
      MockEventSource.instances[0].emitOpen();
    });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 实时流在线');
    expect(container.querySelector('[data-status-icon="connected"]')).not.toBeNull();
    const pulseRing = container.querySelector('.status-pulse-ring');
    expect(pulseRing).not.toBeNull();
    expect(pulseRing).toHaveAttribute('aria-hidden', 'true');

    act(() => {
      MockEventSource.instances[0].emitError();
    });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');
    expect(container.querySelector('[data-status-icon="reconnecting"]')).not.toBeNull();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();

    act(() => {
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
    });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(container.querySelector('[data-status-icon="disconnected"]')).not.toBeNull();

    act(() => {
      syncSseConnection(false);
    });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports explicit status prop and pill variant with accessible semantics across all states', async () => {
    const { container, rerender } = render(<SseStatusBadge status="disconnected" variant="pill" />);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('SSE 已断开');
    expect(status).toHaveClass('rounded-full', 'border-border-danger', 'bg-surface-danger');
    expect(container.querySelector('[data-status-icon="disconnected"]')).toHaveAttribute(
      'aria-hidden',
      'true'
    );

    rerender(<SseStatusBadge status="reconnecting" variant="pill" />);
    expect(status).toHaveTextContent('SSE 重连中');
    expect(status).toHaveClass('border-border-warning', 'bg-surface-warning');
    expect(container.querySelector('[data-status-icon="reconnecting"]')).toHaveAttribute(
      'aria-hidden',
      'true'
    );

    rerender(<SseStatusBadge status="connected" variant="pill" />);
    expect(status).toHaveTextContent('SSE 实时流在线');
    expect(status).toHaveClass('border-border-success', 'bg-surface-success');
    expect(container.querySelector('[data-status-icon="connected"]')).toHaveAttribute(
      'aria-hidden',
      'true'
    );

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('prefers explicit status prop over live SSE store state and applies inline text tone classes', () => {
    act(() => {
      syncSseConnection(true);
    });
    act(() => {
      MockEventSource.instances[0].emitOpen();
    });

    try {
      const { rerender } = render(<SseStatusBadge status="disconnected" variant="inline" />);
      const status = screen.getByRole('status');
      expect(status).toHaveTextContent('SSE 已断开');
      expect(status).not.toHaveClass('rounded-full');
      expect(screen.getByText('SSE 已断开')).toHaveClass('text-ink-danger');

      rerender(<SseStatusBadge status="reconnecting" variant="inline" />);
      expect(screen.getByText('SSE 重连中')).toHaveClass('text-ink-warning');

      rerender(<SseStatusBadge variant="inline" />);
      expect(screen.getByText('SSE 实时流在线')).toHaveClass('text-ink-secondary');
    } finally {
      act(() => {
        syncSseConnection(false);
      });
    }
  });

  it('cleans up SSE subscription on unmount and guards reconnecting spinner with motion-reduce', () => {
    const { container, unmount } = render(<SseStatusBadge />);

    act(() => {
      syncSseConnection(true);
    });
    const spinner = container.querySelector('[data-status-icon="reconnecting"]');
    expect(spinner).toHaveClass('animate-spin', 'motion-reduce:animate-none');

    unmount();

    expect(() => {
      act(() => {
        MockEventSource.instances[0].emitOpen();
        MockEventSource.instances[0].emitError();
        syncSseConnection(false);
      });
    }).not.toThrow();
  });

  it('falls back safely to disconnected when given an unknown or prototype-key runtime status', () => {
    const { container, rerender } = render(
      <SseStatusBadge status={'constructor' as unknown as 'disconnected'} variant="pill" />
    );
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(container.querySelector('[data-status-icon="disconnected"]')).not.toBeNull();

    rerender(<SseStatusBadge status={'toString' as unknown as 'disconnected'} variant="inline" />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(container.querySelector('[data-status-icon="disconnected"]')).not.toBeNull();
  });
});
