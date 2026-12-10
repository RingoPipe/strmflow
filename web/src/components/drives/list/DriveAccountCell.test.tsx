import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DriveAccountCell } from './DriveAccountCell';
import type { DriveCarrierMeta } from './driveListTypes';

function renderCell(carrierMeta: DriveCarrierMeta) {
  return render(
    <table>
      <tbody>
        <tr>
          <DriveAccountCell carrierMeta={carrierMeta} />
        </tr>
      </tbody>
    </table>
  );
}

describe('DriveAccountCell', () => {
  it('renders account name, watch account badge, and pool carrier badge', () => {
    renderCell({
      accountName: 'Primary OAuth',
      watchAccountName: 'Dedicated Watcher',
      carrierBadge: {
        kind: 'pool',
        label: '载体：SA Pool 1 (4 账号)',
        title: '使用账号池并发拉取',
      },
      concurrencyLabel: '自动',
      effectiveCap: 8,
      recommendedCap: 8,
    });

    expect(screen.getByText('Primary OAuth')).toBeInTheDocument();
    const watchBadge = screen.getByText('Push号：Dedicated Watcher');
    expect(watchBadge).toHaveAttribute('title', '专用 Webhook / 增量通知监听账号');

    const poolBadge = screen.getByText('载体：SA Pool 1 (4 账号)');
    expect(poolBadge).toHaveAttribute('title', '使用账号池并发拉取');
  });

  it('renders single carrier badge and omits watch badge when watchAccountName is null', () => {
    renderCell({
      accountName: 'Solo OAuth',
      watchAccountName: null,
      carrierBadge: {
        kind: 'single',
        label: '载体：单账号',
        title: '单账号串行/低并发',
      },
      concurrencyLabel: '自动',
      effectiveCap: 2,
      recommendedCap: 2,
    });

    expect(screen.getByText('Solo OAuth')).toBeInTheDocument();
    expect(screen.queryByText(/Push号：/)).not.toBeInTheDocument();

    const singleBadge = screen.getByText('载体：单账号');
    expect(singleBadge).toHaveAttribute('title', '单账号串行/低并发');
  });

  it('renders only account name when both watchAccountName and carrierBadge are absent', () => {
    renderCell({
      accountName: 'Minimal Account',
      watchAccountName: null,
      carrierBadge: null,
      concurrencyLabel: '自动',
      effectiveCap: 1,
      recommendedCap: 1,
    });

    expect(screen.getByText('Minimal Account')).toBeInTheDocument();
    expect(screen.queryByText(/Push号：/)).not.toBeInTheDocument();
    expect(screen.queryByText(/载体：/)).not.toBeInTheDocument();
  });
});
