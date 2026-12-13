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

  it('supports explicit status prop and pill variant', () => {
    const { rerender } = render(<SseStatusBadge status="disconnected" variant="pill" />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 已断开');
    expect(screen.getByRole('status')).toHaveClass('rounded-full');

    rerender(<SseStatusBadge status="reconnecting" variant="pill" />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 重连中');

    rerender(<SseStatusBadge status="connected" variant="pill" />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 实时流在线');
  });
});
