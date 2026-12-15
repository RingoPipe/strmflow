import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../../types';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import { buildDriveRowViewModel } from './driveListHelpers';
import { DriveRowActions } from './DriveRowActions';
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

function makeActiveJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Movies Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 100,
    total: 500,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

function renderActions({
  drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' }),
  activeJob,
  pendingJob,
  actions = makeActions(),
}: {
  drive?: ReturnType<typeof makeDrive>;
  activeJob?: ActiveJob;
  pendingJob?: PendingDriveJob;
  actions?: DriveRowActionHandlers;
} = {}) {
  const driveJobById = new Map<string, ActiveJob>();
  if (activeJob) driveJobById.set(drive.drive_id, activeJob);
  const pendingJobs: Record<string, PendingDriveJob> = pendingJob
    ? { [drive.drive_id]: pendingJob }
    : {};
  const row = buildDriveRowViewModel(drive, [makeAccount()], [], driveJobById, pendingJobs);

  const view = render(
    <table>
      <tbody>
        <tr>
          <DriveRowActions row={row} actions={actions} />
        </tr>
      </tbody>
    </table>
  );

  return { ...view, actions, drive };
}

describe('DriveRowActions', () => {
  it('renders idle actions, invokes all handlers, and passes axe accessibility audit', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({
      drive_id: 'drv-1',
      drive_name: 'Movies Drive',
      watch_channel_id: '',
    });

    const { container, actions } = renderActions({ drive });

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '浏览目录树' }));
    expect(actions.onBrowse).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '增量' }));
    expect(actions.onIncrementalSync).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '全量拉取目录树' }));
    expect(actions.onFullTreePull).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '注册 Push 监听' }));
    expect(actions.onToggleWatch).toHaveBeenCalledWith(drive, false);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '重名检测与整合' }));
    expect(actions.onLoadDuplicates).toHaveBeenCalledWith('drv-1');

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '编辑网盘' }));
    expect(actions.onEditDrive).toHaveBeenCalledWith(drive);

    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除网盘' }));
    expect(actions.onDeleteDrive).toHaveBeenCalledWith(drive);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('shows pause/cancel for running job and resume/cancel for paused job', async () => {
    const user = userEvent.setup();
    const runningJob = makeActiveJob({ state: 'running', can_pause: true, can_cancel: true });
    const { actions, unmount } = renderActions({ activeJob: runningJob });

    expect(screen.queryByRole('button', { name: '增量' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    expect(await screen.findByRole('menuitem', { name: '移除网盘' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: /暂停/ }));
    expect(actions.onControlJob).toHaveBeenCalledWith(runningJob, 'pause');

    await user.click(screen.getByRole('button', { name: /停止/ }));
    expect(actions.onControlJob).toHaveBeenCalledWith(runningJob, 'cancel');

    unmount();

    const pausedJob = makeActiveJob({ state: 'paused', can_pause: true, can_cancel: true });
    const pausedView = renderActions({ activeJob: pausedJob });
    await user.click(screen.getByRole('button', { name: /继续/ }));
    expect(pausedView.actions.onControlJob).toHaveBeenCalledWith(pausedJob, 'resume');
  });

  it('handles cancelling job, non-controllable active job, and pending full pull', async () => {
    const user = userEvent.setup();
    const cancellingJob = makeActiveJob({ state: 'cancelling', can_pause: true, can_cancel: true });
    const { unmount } = renderActions({ activeJob: cancellingJob });
    expect(screen.queryByRole('button', { name: /暂停/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /继续/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /停止中/ })).toBeDisabled();
    unmount();

    const nonControllableJob = makeActiveJob({ can_pause: false, can_cancel: false });
    const second = renderActions({ activeJob: nonControllableJob });
    expect(screen.getByRole('button', { name: '增量' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    expect(await screen.findByRole('menuitem', { name: '全量拉取目录树' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    second.unmount();

    renderActions({
      pendingJob: { label: '全量拉取目录树', startedAt: Date.now() },
    });
    expect(screen.getByRole('button', { name: '增量' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Movies Drive' }));
    expect(await screen.findByRole('menuitem', { name: '全量拉取中...' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '移除网盘' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
  });
});
