import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import { DriveListRow } from './DriveListRow';
import { buildDriveRowViewModel } from './driveListHelpers';
import type { DriveRowActionHandlers, PendingDriveJob } from './driveListTypes';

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

function renderRow({
  drive = makeDrive(),
  accounts = [makeAccount()],
  pools = [],
  activeJob,
  pendingJob,
  actions = makeActions(),
}: {
  drive?: ReturnType<typeof makeDrive>;
  accounts?: ReturnType<typeof makeAccount>[];
  pools?: ReturnType<typeof makePool>[];
  activeJob?: ActiveJob;
  pendingJob?: PendingDriveJob;
  actions?: DriveRowActionHandlers;
} = {}) {
  const driveJobById = new Map<string, ActiveJob>();
  if (activeJob) {
    driveJobById.set(drive.drive_id, activeJob);
  }
  const pendingJobs: Record<string, PendingDriveJob> = pendingJob
    ? { [drive.drive_id]: pendingJob }
    : {};

  const row = buildDriveRowViewModel(drive, accounts, pools, driveJobById, pendingJobs);
  const view = render(
    <table>
      <tbody>
        <DriveListRow row={row} jobsFetchedAt={Date.now()} actions={actions} />
      </tbody>
    </table>
  );
  return { ...view, actions, drive };
}

describe('DriveListRow', () => {
  it('renders idle drive details, carrier badges, and triggers row actions', async () => {
    const user = userEvent.setup();
    const watchAcc = makeAccount({ id: 'acc-watch', name: 'Push Watcher' });
    const pool = makePool({ id: 'pool-1', name: 'SA Pool 1', account_ids: ['acc-1'] });
    const drive = makeDrive({
      drive_id: 'drv-1',
      drive_name: '4K Cinema',
      watch_account_id: 'acc-watch',
      pool_id: 'pool-1',
      total_nodes: 4321,
      start_page_token: '888',
      watch_channel_id: 'ch-1',
      remark: '',
    });

    const { actions } = renderRow({
      drive,
      accounts: [makeAccount(), watchAcc],
      pools: [pool],
    });

    expect(screen.getByText('4K Cinema')).toBeInTheDocument();
    expect(screen.getByText('共享盘')).toBeInTheDocument();
    expect(screen.getByText('drv-1')).toBeInTheDocument();
    expect(screen.getByText('Push：Push Watcher')).toBeInTheDocument();
    expect(screen.getByText(/载体：SA Pool 1/)).toBeInTheDocument();
    expect(screen.getByText('4,321')).toBeInTheDocument();
    expect(screen.getByText('Push监听')).toBeInTheDocument();
    expect(screen.getByText('#888')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '添加备注' }));
    expect(actions.onEditDrive).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：4K Cinema' }));
    await user.click(await screen.findByRole('menuitem', { name: '浏览目录树' }));
    expect(actions.onBrowse).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '全量' }));
    expect(actions.onFullTreePull).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：4K Cinema' }));
    await user.click(await screen.findByRole('menuitem', { name: '增量同步' }));
    expect(actions.onIncrementalSync).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：4K Cinema' }));
    await user.click(await screen.findByRole('menuitem', { name: '停用 Push 监听' }));
    expect(actions.onToggleWatch).toHaveBeenCalledWith(drive, true);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：4K Cinema' }));
    await user.click(await screen.findByRole('menuitem', { name: '重名检测与整合' }));
    expect(actions.onLoadDuplicates).toHaveBeenCalledWith('drv-1');

    await user.click(screen.getByRole('button', { name: '更多网盘操作：4K Cinema' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除网盘' }));
    expect(actions.onDeleteDrive).toHaveBeenCalledWith(drive);
  });

  it('renders active job progress with pause/resume and cancel controls', async () => {
    const user = userEvent.setup();
    const pausedJob: ActiveJob = {
      id: 'job-1',
      kind: 'tree_pull',
      target_id: 'drv-1',
      target_name: 'Media Team Drive',
      action_label: '全量拉取目录树',
      phase: '拉取目录节点中',
      processed: 500,
      total: 1000,
      started_at: '2026-01-01T00:00:00Z',
      elapsed_seconds: 20,
      state: 'paused',
      can_pause: true,
      can_cancel: true,
    };

    const { actions } = renderRow({ activeJob: pausedJob });

    expect(screen.getByText('500')).toBeInTheDocument();
    expect(screen.getByText(/\/ ~1,000/)).toBeInTheDocument();
    expect(screen.getByText('拉取目录节点中')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '全量' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    expect(await screen.findByRole('menuitem', { name: '移除网盘' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: /继续/ }));
    expect(actions.onControlJob).toHaveBeenCalledWith(pausedJob, 'resume');

    await user.click(screen.getByRole('button', { name: /停止/ }));
    expect(actions.onControlJob).toHaveBeenCalledWith(pausedJob, 'cancel');
  });

  it('renders pending full pull state and disables destructive actions', async () => {
    const user = userEvent.setup();
    renderRow({
      pendingJob: { label: '全量拉取目录树', startedAt: Date.now() },
    });

    expect(screen.getByText('正在启动全量拉取目录树...')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /拉取中/ })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    expect(await screen.findByRole('menuitem', { name: '增量同步' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '移除网盘' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
  });

  it('disables cancel button and hides pause when active job is cancelling', () => {
    const cancellingJob: ActiveJob = {
      id: 'job-2',
      kind: 'tree_pull',
      target_id: 'drv-1',
      target_name: 'Media Team Drive',
      action_label: '全量拉取目录树',
      phase: '正在停止',
      processed: 10,
      total: 0,
      started_at: '2026-01-01T00:00:00Z',
      elapsed_seconds: 5,
      state: 'cancelling',
      can_pause: true,
      can_cancel: true,
    };

    renderRow({ activeJob: cancellingJob });

    expect(screen.queryByRole('button', { name: /暂停/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /继续/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /停止中/ })).toBeDisabled();
  });
});
