import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { resetOverviewStore, setOverviewSnapshot } from '../../../stores/overviewStore';
import { makeOverview } from '../../../test/fixtures';
import { HeaderStatusMetrics } from './HeaderStatusMetrics';

describe('HeaderStatusMetrics', () => {
  afterEach(() => {
    act(() => {
      resetOverviewStore();
    });
  });

  it('renders fallback values when overview is null or uptime_display is empty', () => {
    render(<HeaderStatusMetrics driveCount={2} taskCount={5} />);

    expect(screen.getByText('2')).toBeInTheDocument();
    expect(screen.getByText('0/5')).toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();

    act(() => {
      setOverviewSnapshot(makeOverview({ enabled_tasks: 3, uptime_display: '' }));
    });

    expect(screen.getByText('3/5')).toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();

    act(() => {
      setOverviewSnapshot(makeOverview({ enabled_tasks: 4, uptime_display: '2d 5h' }));
    });

    expect(screen.getByText('4/5')).toBeInTheDocument();
    expect(screen.getByText('2d 5h')).toBeInTheDocument();
  });
});
