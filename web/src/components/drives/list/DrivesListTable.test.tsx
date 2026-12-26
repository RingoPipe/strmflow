import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import * as mediaQuery from '../../../hooks/useMediaQuery';
import * as streamCalibration from '../../../utils/streamCalibration';
import * as driveListHelpers from './driveListHelpers';
import { DrivesListTable } from './DrivesListTable';
import type { DriveRowActionHandlers } from './driveListTypes';

function makeActions(overrides: Partial<DriveRowActionHandlers> = {}): DriveRowActionHandlers {
  return {
    onBrowse: vi.fn(),
    onIncrementalSync: vi.fn().mockResolvedValue(undefined),
    onFullTreePull: vi.fn().mockResolvedValue(undefined),
    onToggleWatch: vi.fn().mockResolvedValue(undefined),
    onLoadDuplicates: vi.fn(),
    onEditDrive: vi.fn(),
    onDeleteDrive: vi.fn().mockResolvedValue(undefined),
    onControlJob: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

describe('DrivesListTable', () => {
  it('renders column headers and empty state when drives list is empty', async () => {
    const { container } = render(
      <DrivesListTable
        drives={[]}
        accounts={[]}
        pools={[]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={makeActions()}
      />
    );

    expect(screen.getByRole('columnheader', { name: '网盘名称 / Drive ID' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '所属账号' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '索引节点数 / 同步进度' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '游标 / Push 状态' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '备注' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '操作' })).toBeInTheDocument();
    expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders drive rows, wires actions, and passes axe accessibility audit', async () => {
    const user = userEvent.setup();
    const actions = makeActions();
    const driveA = makeDrive({ drive_id: 'drv-a', drive_name: 'Movies Drive', total_nodes: 320 });
    const driveB = makeDrive({
      drive_id: 'drv-b',
      drive_name: 'TV Drive',
      pool_id: 'pool-1',
      total_nodes: 890,
      remark: '4K 库',
    });

    const { container } = render(
      <DrivesListTable
        drives={[driveA, driveB]}
        accounts={[makeAccount()]}
        pools={[makePool({ id: 'pool-1', name: 'SA Pool 1' })]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={actions}
      />
    );

    expect(screen.getByText('Movies Drive')).toBeInTheDocument();
    expect(screen.getByText('TV Drive')).toBeInTheDocument();
    expect(screen.getByText('4K 库')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多网盘操作：TV Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除网盘' }));
    expect(actions.onDeleteDrive).toHaveBeenCalledWith(driveB);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('memoizes drive carrier metadata across active job poll ticks', () => {
    const drives = [
      makeDrive({ drive_id: 'drv-a', drive_name: 'Movies Drive', pool_id: 'pool-1' }),
      makeDrive({ drive_id: 'drv-b', drive_name: 'TV Drive', pool_id: 'pool-1' }),
    ];
    const accounts = [makeAccount({ id: 'acc-1', name: 'SA 1' })];
    const pools = [makePool({ id: 'pool-1', name: 'SA Pool 1', account_ids: ['acc-1'] })];
    const actions = makeActions();

    const indexSpy = vi.spyOn(streamCalibration, 'buildCarrierLookupIndex');
    const metaSpy = vi.spyOn(driveListHelpers, 'resolveDriveCarrierMeta');

    try {
      const firstJob: ActiveJob = {
        id: 'job-1',
        kind: 'tree_pull',
        target_id: 'drv-a',
        target_name: 'Movies Drive',
        action_label: '全量拉取',
        phase: '扫描目录',
        processed: 20,
        total: 100,
        started_at: '2026-01-01T00:00:00Z',
        state: 'running',
        can_pause: true,
        can_cancel: true,
      };
      const secondJob: ActiveJob = { ...firstJob, processed: 65, phase: '写入索引中' };

      const { rerender } = render(
        <DrivesListTable
          drives={drives}
          accounts={accounts}
          pools={pools}
          driveJobById={new Map([['drv-a', firstJob]])}
          pendingJobs={{}}
          jobsFetchedAt={1000}
          actions={actions}
        />
      );

      expect(indexSpy).toHaveBeenCalledTimes(1);
      expect(metaSpy).toHaveBeenCalledTimes(drives.length);
      expect(screen.getByText('扫描目录')).toBeInTheDocument();

      rerender(
        <DrivesListTable
          drives={drives}
          accounts={accounts}
          pools={pools}
          driveJobById={new Map([['drv-a', secondJob]])}
          pendingJobs={{}}
          jobsFetchedAt={3000}
          actions={actions}
        />
      );

      expect(indexSpy).toHaveBeenCalledTimes(1);
      expect(metaSpy).toHaveBeenCalledTimes(drives.length);
      expect(screen.getByText('写入索引中')).toBeInTheDocument();
    } finally {
      vi.restoreAllMocks();
    }
  });

  it('renders mobile empty state and DriveMobileCard with active/pending jobs, watch badge, and remark action', async () => {
    const user = userEvent.setup();
    vi.spyOn(mediaQuery, 'useIsMobile').mockReturnValue(true);

    try {
      const actions = makeActions();
      const { rerender } = render(
        <DrivesListTable
          drives={[]}
          accounts={[]}
          pools={[]}
          driveJobById={new Map()}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          actions={actions}
        />
      );

      expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();
      expect(screen.queryByRole('table')).not.toBeInTheDocument();

      const watchAcc = makeAccount({ id: 'acc-watch', name: 'Push Watcher' });
      const drive = makeDrive({
        drive_id: 'drv-mob',
        drive_name: 'Mobile Drive',
        account_id: 'acc-1',
        watch_account_id: 'acc-watch',
        pool_id: 'pool-1',
        watch_channel_id: 'ch-1',
        start_page_token: '777',
        total_nodes: 550,
        remark: 'mobile note',
      });
      const activeJob: ActiveJob = {
        id: 'job-mob',
        kind: 'tree_pull',
        target_id: 'drv-mob',
        target_name: 'Mobile Drive',
        action_label: '全量拉取',
        phase: '扫描中',
        processed: 50,
        total: 100,
        started_at: '2026-01-01T00:00:00Z',
        elapsed_seconds: 8,
        state: 'running',
        can_pause: true,
        can_cancel: true,
      };

      rerender(
        <DrivesListTable
          drives={[drive]}
          accounts={[makeAccount({ id: 'acc-1', name: 'Primary OAuth' }), watchAcc]}
          pools={[makePool({ id: 'pool-1', name: 'SA Pool 1', account_ids: ['acc-1'] })]}
          driveJobById={new Map([['drv-mob', activeJob]])}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          actions={actions}
        />
      );

      const card = screen.getByTestId('drive-mobile-card-drv-mob');
      expect(card).toHaveClass('sf-row-selected');
      expect(screen.getByText('扫描中')).toBeInTheDocument();
      expect(screen.getByText('游标 #777')).toBeInTheDocument();
      expect(screen.getByText('Push：Push Watcher')).toBeInTheDocument();
      expect(screen.getByText(/载体：SA Pool 1/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '备注：mobile note' }));
      expect(actions.onEditDrive).toHaveBeenCalledWith(drive);
    } finally {
      vi.restoreAllMocks();
    }
  });
});
