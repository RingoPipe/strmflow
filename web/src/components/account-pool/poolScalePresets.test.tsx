import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { AccountHealthSnapshot, PoolScheduleStrategy } from '../../types/accounts';
import { DriveRoleBadge } from '../accounts/DriveRoleBadge';
import { HealthBadge } from './HealthBadge';
import {
  POOL_SCALE_PRESETS,
  driveRoleMeta,
  formatNodeScale,
  recommendPoolSizing,
  strategyLabel,
} from './poolScalePresets';

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 0,
    total_requests: 10,
    total_errors: 0,
    avg_latency_ms: 30,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

describe('poolScalePresets', () => {
  it('defines 5 scale presets with monotonically increasing concurrency and minSa', () => {
    expect(POOL_SCALE_PRESETS.map((p) => p.key)).toEqual([
      'small',
      'medium',
      'medium_large',
      'large',
      'xlarge',
    ]);

    for (let i = 1; i < POOL_SCALE_PRESETS.length; i++) {
      expect(POOL_SCALE_PRESETS[i].concurrency).toBeGreaterThan(
        POOL_SCALE_PRESETS[i - 1].concurrency
      );
      expect(POOL_SCALE_PRESETS[i].minSa).toBeGreaterThan(POOL_SCALE_PRESETS[i - 1].minSa);
    }
  });

  it('recommends expected pool sizing preset and adaptiveCap across all node thresholds', () => {
    // Unknown / empty / non-finite drive defaults to medium_large with cap 16
    expect(recommendPoolSizing(0)).toEqual({ preset: POOL_SCALE_PRESETS[2], adaptiveCap: 16 });
    expect(recommendPoolSizing(-500)).toEqual({ preset: POOL_SCALE_PRESETS[2], adaptiveCap: 16 });
    expect(recommendPoolSizing(Number.NaN)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 16,
    });
    expect(recommendPoolSizing(Number.POSITIVE_INFINITY)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 16,
    });
    expect(recommendPoolSizing(Number.NEGATIVE_INFINITY)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 16,
    });

    // Small: < 20,000
    expect(recommendPoolSizing(1)).toEqual({ preset: POOL_SCALE_PRESETS[0], adaptiveCap: 4 });
    expect(recommendPoolSizing(19_999)).toEqual({ preset: POOL_SCALE_PRESETS[0], adaptiveCap: 4 });

    // Medium: 20,000 .. 99,999 -> clamp(ceil(nodes / 6000), 5, 10)
    expect(recommendPoolSizing(20_000)).toEqual({ preset: POOL_SCALE_PRESETS[1], adaptiveCap: 5 });
    expect(recommendPoolSizing(42_000)).toEqual({ preset: POOL_SCALE_PRESETS[1], adaptiveCap: 7 });
    expect(recommendPoolSizing(99_999)).toEqual({ preset: POOL_SCALE_PRESETS[1], adaptiveCap: 10 });

    // Medium-large: 100,000 .. 299,999 -> clamp(ceil(nodes / 15000), 10, 16)
    expect(recommendPoolSizing(100_000)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 10,
    });
    expect(recommendPoolSizing(180_000)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 12,
    });
    expect(recommendPoolSizing(299_999)).toEqual({
      preset: POOL_SCALE_PRESETS[2],
      adaptiveCap: 16,
    });

    // Large: 300,000 .. 599,999
    expect(recommendPoolSizing(300_000)).toEqual({
      preset: POOL_SCALE_PRESETS[3],
      adaptiveCap: 20,
    });
    expect(recommendPoolSizing(599_999)).toEqual({
      preset: POOL_SCALE_PRESETS[3],
      adaptiveCap: 20,
    });

    // XLarge: 600,000 .. 1,199,999 -> cap 24; >= 1,200,000 -> cap 32
    expect(recommendPoolSizing(600_000)).toEqual({
      preset: POOL_SCALE_PRESETS[4],
      adaptiveCap: 24,
    });
    expect(recommendPoolSizing(1_199_999)).toEqual({
      preset: POOL_SCALE_PRESETS[4],
      adaptiveCap: 24,
    });
    expect(recommendPoolSizing(1_200_000)).toEqual({
      preset: POOL_SCALE_PRESETS[4],
      adaptiveCap: 32,
    });
  });

  it('maps strategy keys to Chinese labels with fallback for unknown values', () => {
    expect(strategyLabel('least_inflight')).toBe('最小并发 + 健康度优先');
    expect(strategyLabel('round_robin')).toBe('轮询分发');
    expect(strategyLabel('failover')).toBe('主备故障转移');
    expect(strategyLabel('custom_strategy' as PoolScheduleStrategy)).toBe('custom_strategy');
  });

  it('renders HealthBadge for undefined, healthy, cooling, dead, and disabled states', () => {
    const { rerender } = render(<HealthBadge />);
    expect(screen.getByText('健康')).toBeInTheDocument();

    rerender(<HealthBadge health={makeHealth({ status: 'healthy' })} />);
    expect(screen.getByText('健康')).toBeInTheDocument();

    rerender(
      <HealthBadge health={makeHealth({ status: 'cooling', cooldown_remaining_secs: 42 })} />
    );
    expect(screen.getByText('冷却中 42s')).toBeInTheDocument();

    rerender(<HealthBadge health={makeHealth({ status: 'dead', dead_reason: null })} />);
    expect(screen.getByText('授权失效')).toHaveAttribute('title', '凭据失效，请重新授权');

    rerender(<HealthBadge health={makeHealth({ status: 'dead', dead_reason: 'invalid_grant' })} />);
    expect(screen.getByText('授权失效')).toHaveAttribute('title', 'invalid_grant');

    rerender(<HealthBadge health={makeHealth({ status: 'disabled' })} />);
    expect(screen.getByText('已禁用')).toBeInTheDocument();
  });

  it('re-exports formatNodeScale, DriveRoleBadge, and driveRoleMeta', () => {
    expect(typeof formatNodeScale).toBe('function');
    expect(typeof driveRoleMeta).toBe('function');
    render(<DriveRoleBadge role="manager" />);
    expect(screen.getByText('管理员')).toBeInTheDocument();
  });
});
