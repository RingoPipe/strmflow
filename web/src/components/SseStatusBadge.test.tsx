import { act, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { syncSseConnection } from '../stores/sseLogStore';
import { MockEventSource } from '../test/setup';
import { SseStatusBadge } from './SseStatusBadge';

describe('SseStatusBadge', () => {
  it('renders connecting state by default and reacts to SSE open/error/disconnect events', () => {
    const { container } = render(<SseStatusBadge />);

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveAttribute('aria-atomic', 'true');
    expect(status).toHaveTextContent('连接中');
    expect(container.querySelector('[data-status-icon="off"]')).not.toBeNull();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();

    act(() => {
      syncSseConnection(true);
    });
    expect(MockEventSource.instances).toHaveLength(1);
    expect(screen.getByText('连接中')).toBeInTheDocument();

    act(() => {
      MockEventSource.instances[0].emitOpen();
    });
    expect(screen.getByRole('status')).toHaveTextContent('SSE 实时流在线');
    expect(container.querySelector('[data-status-icon="on"]')).not.toBeNull();
    const pulseRing = container.querySelector('.status-pulse-ring');
    expect(pulseRing).not.toBeNull();
    expect(pulseRing).toHaveAttribute('aria-hidden', 'true');

    act(() => {
      MockEventSource.instances[0].emitError();
    });
    expect(screen.getByText('连接中')).toBeInTheDocument();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();

    act(() => {
      MockEventSource.instances[0].emitOpen();
    });
    expect(screen.getByText('SSE 实时流在线')).toBeInTheDocument();

    act(() => {
      syncSseConnection(false);
    });
    expect(screen.getByText('连接中')).toBeInTheDocument();
    expect(container.querySelector('.status-pulse-ring')).toBeNull();
  });
});
