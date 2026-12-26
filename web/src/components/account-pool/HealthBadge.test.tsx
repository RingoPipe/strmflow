import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { AccountHealthSnapshot } from '../../types/accounts';
import { HealthBadge } from './HealthBadge';

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 0,
    total_requests: 12,
    total_errors: 0,
    avg_latency_ms: 35,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

describe('HealthBadge', () => {
  it('renders healthy state when health is omitted or explicitly healthy without denied drives', () => {
    const { rerender } = render(<HealthBadge />);
    expect(screen.getByText('健康')).toBeInTheDocument();

    rerender(<HealthBadge health={makeHealth({ status: 'healthy', denied_drives: [] })} />);
    expect(screen.getByText('健康')).toBeInTheDocument();
  });

  it('renders restricted badge with generic fallback tooltip when restricted has no denied drives', () => {
    render(<HealthBadge health={makeHealth({ status: 'restricted', denied_drives: [] })} />);
    const badge = screen.getByText('部分受限');
    expect(badge).toHaveAttribute('title', '部分网盘读取受限 · 点击重置健康可立即恢复');
  });

  it('treats healthy status with denied_drives as restricted and falls back to drive ID when name is missing', () => {
    const driveNames = new Map<string, string>([['drv-1', '电影盘']]);
    render(
      <HealthBadge
        health={makeHealth({ status: 'healthy', denied_drives: ['drv-1', 'drv-unknown'] })}
        activeDriveId="drv-2"
        driveNamesById={driveNames}
      />
    );
    const badge = screen.getByText('部分受限');
    expect(badge).toHaveAttribute(
      'title',
      '受限网盘：电影盘、drv-unknown（读取受限）· 点击重置健康可立即恢复'
    );
  });

  it('renders current-drive restricted label when activeDriveId is in denied_drives', () => {
    render(
      <HealthBadge
        health={makeHealth({ status: 'restricted', denied_drives: ['drv-1'] })}
        activeDriveId="drv-1"
        driveNamesById={new Map([['drv-1', '动漫盘']])}
      />
    );
    const badge = screen.getByText('当前盘受限');
    expect(badge).toHaveAttribute('title', '受限网盘：动漫盘（读取受限）· 点击重置健康可立即恢复');
  });

  it('renders cooling, dead (with and without reason), and disabled states', () => {
    const { rerender } = render(
      <HealthBadge health={makeHealth({ status: 'cooling', cooldown_remaining_secs: 19 })} />
    );
    expect(screen.getByText('冷却中 19s')).toBeInTheDocument();

    rerender(<HealthBadge health={makeHealth({ status: 'dead', dead_reason: null })} />);
    expect(screen.getByText('授权失效')).toHaveAttribute('title', '凭据失效，请重新授权');

    rerender(<HealthBadge health={makeHealth({ status: 'dead', dead_reason: 'token_expired' })} />);
    expect(screen.getByText('授权失效')).toHaveAttribute('title', 'token_expired');

    rerender(<HealthBadge health={makeHealth({ status: 'disabled' })} />);
    expect(screen.getByText('已禁用')).toBeInTheDocument();
  });

  it('clamps non-finite or negative cooldown_remaining_secs to 0s and passes axe-core', async () => {
    const { container, rerender } = render(
      <HealthBadge
        health={makeHealth({ status: 'cooling', cooldown_remaining_secs: Number.NaN })}
      />
    );
    expect(screen.getByText('冷却中 0s')).toBeInTheDocument();

    rerender(
      <HealthBadge health={makeHealth({ status: 'cooling', cooldown_remaining_secs: -15 })} />
    );
    expect(screen.getByText('冷却中 0s')).toBeInTheDocument();

    rerender(
      <HealthBadge
        health={makeHealth({ status: 'restricted', denied_drives: ['drv-1'] })}
        activeDriveId="drv-1"
      />
    );
    const results = await axe.run(container, { rules: { 'color-contrast': { enabled: false } } });
    expect(results.violations).toEqual([]);
  });
});
