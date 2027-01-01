import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { Virtualizer } from '@tanstack/react-virtual';
import { describe, expect, it, vi } from 'vitest';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import { LiveLogsStream } from './LiveLogsStream';

function makeLog(id: number): DisplayLogEvent {
  return {
    id,
    timestamp: `2026-01-02T10:00:0${id}Z`,
    formattedTime: `10:00:0${id}`,
    level: 'INFO',
    scope: 'sync',
    message: `log-entry-${id}`,
  };
}

describe('LiveLogsStream', () => {
  it('renders valid virtual rows and skips stale out-of-bounds virtual indices', async () => {
    const user = userEvent.setup();
    const onSelectScope = vi.fn();
    const scrollContainerRef = createRef<HTMLDivElement>();
    const rowVirtualizer = {
      getTotalSize: () => 88,
      getVirtualItems: () => [
        { key: 'valid-0', index: 0, start: 0, size: 44, end: 44, lane: 0 },
        { key: 'stale-5', index: 5, start: 44, size: 44, end: 88, lane: 0 },
      ],
      measureElement: vi.fn(),
    } as unknown as Virtualizer<HTMLDivElement, Element>;

    render(
      <LiveLogsStream
        headingId="live-logs-heading"
        filteredLogs={[makeLog(1)]}
        paused={false}
        scrollContainerRef={scrollContainerRef}
        rowVirtualizer={rowVirtualizer}
        onScroll={vi.fn()}
        activeScope="sync"
        onSelectScope={onSelectScope}
      />
    );

    expect(screen.getByRole('heading', { name: '实时日志流' })).toBeInTheDocument();
    expect(screen.getByText('log-entry-1')).toBeInTheDocument();
    expect(screen.getByRole('log', { name: '实时运行日志' })).toHaveAttribute(
      'aria-live',
      'polite'
    );

    const scopeBtn = screen.getByRole('button', { name: '[sync]' });
    expect(scopeBtn).toHaveAttribute('aria-pressed', 'true');
    await user.click(scopeBtn);
    expect(onSelectScope).toHaveBeenCalledWith('sync');
  });
});
