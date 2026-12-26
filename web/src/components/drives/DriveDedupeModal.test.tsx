import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AccountDriveRole, AccountPool, GoogleAccount } from '../../types/accounts';
import type { ActiveJob } from '../../types/common';
import type { DriveDedupeOptions, DriveDedupeReport, DriveRecord } from '../../types/drives';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import { DEFAULT_DEDUPE_OPTS } from './driveHelpers';
import * as dedupeWriteAccess from './dedupeWriteAccess';
import type { DriveTreeController } from './useDriveTree';
import { DriveDedupeModal } from './DriveDedupeModal';

function makeReport(overrides: Partial<DriveDedupeReport> = {}): DriveDedupeReport {
  return {
    drive_id: 'drv-1',
    drive_name: 'Media Team Drive',
    dry_run: true,
    duration_ms: 140,
    dirs_merged: 2,
    children_moved: 5,
    duplicate_dirs_trashed: 2,
    identical_files_trashed: 1,
    mismatch_files_trashed: 0,
    mismatch_files_renamed: 1,
    mismatch_groups_skipped: 0,
    zero_byte_files_trashed: 1,
    empty_dirs_trashed: 3,
    remaining_duplicate_groups: 0,
    actions: [
      {
        kind: 'merge_dir',
        path: '/Movies',
        node_id: 'dir-1',
        detail: '合并 2 个同名目录',
      },
    ],
    errors: [],
    ...overrides,
  };
}

function makeDedupeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-dedupe-1',
    kind: 'drive_dedupe',
    target_id: 'drv-1',
    target_name: 'Media Team Drive',
    action_label: '一键整合',
    phase: '正在合并同名目录',
    processed: 40,
    total: 100,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: false,
    can_cancel: true,
    ...overrides,
  };
}

function DedupeModalHarness({
  initialOpen = true,
  drives = [makeDrive()],
  accounts = [makeAccount()],
  pools = [makePool({ id: 'pool-1', name: 'Write Pool', account_ids: ['acc-1'] })],
  accountDriveRoles = [],
  activeJobs = [],
  initialReport = null,
  initialRunning = false,
  openEditDriveModal = vi.fn(),
  controlDriveJob = vi.fn().mockResolvedValue(undefined),
  runDedupeAction = vi.fn().mockResolvedValue(undefined),
}: {
  initialOpen?: boolean;
  drives?: DriveRecord[];
  accounts?: GoogleAccount[];
  pools?: AccountPool[];
  accountDriveRoles?: AccountDriveRole[];
  activeJobs?: ActiveJob[];
  initialReport?: DriveDedupeReport | null;
  initialRunning?: boolean;
  openEditDriveModal?: DriveTreeController['openEditDriveModal'];
  controlDriveJob?: DriveTreeController['controlDriveJob'];
  runDedupeAction?: DriveTreeController['runDedupeAction'];
}) {
  const [showDedupeModal, setShowDedupeModal] = useState(initialOpen);
  const [dedupeOpts, setDedupeOpts] = useState<DriveDedupeOptions>(DEFAULT_DEDUPE_OPTS);
  const [dedupeReport, setDedupeReport] = useState<DriveDedupeReport | null>(initialReport);

  const ctrl = {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    dupDriveId: drives[0]?.drive_id || 'drv-1',
    showDedupeModal,
    setShowDedupeModal,
    dedupeOpts,
    setDedupeOpts,
    runningDedupe: initialRunning,
    dedupeReport,
    setDedupeReport,
    openEditDriveModal,
    controlDriveJob,
    runDedupeAction,
  } as unknown as DriveTreeController;

  return <DriveDedupeModal ctrl={ctrl} />;
}

describe('DriveDedupeModal', () => {
  it('renders nothing when showDedupeModal is false', () => {
    render(<DedupeModalHarness initialOpen={false} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('requires dry-run preview before execution and clears stale report when options change', async () => {
    const user = userEvent.setup();
    const runDedupeAction = vi.fn().mockResolvedValue(undefined);

    render(<DedupeModalHarness initialReport={makeReport()} runDedupeAction={runDedupeAction} />);

    const dialog = screen.getByRole('dialog', {
      name: /一键整合（合并同名目录 \/ 去重 \/ 清理空项）/,
    });

    // With dry-run report present, report card is rendered and execute button is enabled
    expect(within(dialog).getByText('演练预览 (Dry-Run) 报告')).toBeInTheDocument();
    expect(within(dialog).getByText('合并 2 个同名目录')).toBeInTheDocument();
    const execBtn = within(dialog).getByRole('button', { name: /确认执行整合/ });
    expect(execBtn).toBeEnabled();

    await user.click(execBtn);
    expect(runDedupeAction).toHaveBeenCalledWith(false);

    // Changing a switch clears the dry-run report and disables execution again
    const mergeSwitch = within(dialog).getByRole('switch', { name: '合并同名文件夹' });
    expect(mergeSwitch).toHaveAttribute('aria-checked', 'true');
    await user.click(mergeSwitch);
    expect(mergeSwitch).toHaveAttribute('aria-checked', 'false');
    expect(within(dialog).queryByText('演练预览 (Dry-Run) 报告')).not.toBeInTheDocument();
    expect(execBtn).toBeDisabled();

    // Clicking dry-run triggers runDedupeAction(true)
    await user.click(within(dialog).getByRole('button', { name: /生成预览 \(Dry-Run\)/ }));
    expect(runDedupeAction).toHaveBeenCalledWith(true);

    // Selecting mismatch policy and write pool updates options
    await user.click(within(dialog).getByRole('button', { name: /保留最大份/ }));
    const poolSelect = within(dialog).getByLabelText('选择写入流载体号池');
    await user.selectOptions(poolSelect, 'pool-1');
    expect(poolSelect).toHaveValue('pool-1');
  });

  it('shows blocked write-access badge and navigates to edit drive modal via 换绑读写账号', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({ drive_id: 'drv-1', account_id: 'acc-ro' });
    const openEditDriveModal = vi.fn();

    render(
      <DedupeModalHarness
        drives={[drive]}
        accounts={[makeAccount({ id: 'acc-ro', name: 'RO Account', read_only_lock: true })]}
        pools={[]}
        initialReport={makeReport()}
        openEditDriveModal={openEditDriveModal}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('无可用可写账号 · 仅预览')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: /确认执行整合/ })).toBeDisabled();

    await user.click(within(dialog).getByRole('button', { name: '换绑读写账号' }));
    expect(openEditDriveModal).toHaveBeenCalledWith(drive);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('displays active dedupe job progress banner and invokes cancel control', async () => {
    const user = userEvent.setup();
    const activeJob = makeDedupeJob({ processed: 40, total: 100 });
    const controlDriveJob = vi.fn().mockResolvedValue(undefined);

    const { unmount } = render(
      <DedupeModalHarness
        activeJobs={[activeJob]}
        initialReport={makeReport()}
        controlDriveJob={controlDriveJob}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('正在合并同名目录')).toBeInTheDocument();
    expect(within(dialog).getByText(/进度 40% · 40\/100/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: '后台运行并关闭' })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: /后台执行中/ })).toBeDisabled();

    await user.click(within(dialog).getByRole('button', { name: /停止任务/ }));
    expect(controlDriveJob).toHaveBeenCalledWith(activeJob, 'cancel');

    // When job is already cancelling and total is omitted, stop button is hidden
    unmount();
    render(
      <DedupeModalHarness
        activeJobs={[makeDedupeJob({ state: 'cancelling', total: null, processed: 12, phase: '' })]}
      />
    );
    const cancellingDialog = screen.getByRole('dialog');
    expect(within(cancellingDialog).getByText('正在后台执行一键整合去重...')).toBeInTheDocument();
    expect(within(cancellingDialog).getByText(/已处理 12/)).toBeInTheDocument();
    expect(
      within(cancellingDialog).queryByRole('button', { name: /停止任务/ })
    ).not.toBeInTheDocument();
  });

  it('updates concurrency and allow_over_cap options without clearing the existing dry-run report', async () => {
    const user = userEvent.setup();
    render(<DedupeModalHarness initialReport={makeReport()} />);

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('演练预览 (Dry-Run) 报告')).toBeInTheDocument();

    // Switching to manual mode invokes onChangeOpts({ concurrency })
    await user.click(within(dialog).getByRole('button', { name: '手动指定' }));
    const manualInput = within(dialog).getByRole('spinbutton', { name: '手动指定写入流数' });
    await user.clear(manualInput);
    await user.type(manualInput, '2');

    // Toggling allow_over_cap checkbox invokes onChangeOpts({ allow_over_cap })
    const overCapCheckbox = within(dialog).getByRole('checkbox', {
      name: /允许超过推荐上限/,
      hidden: true,
    });
    await user.click(overCapCheckbox);

    // Report stays visible because concurrency/cap changes use onChangeOpts rather than reset-report
    expect(within(dialog).getByText('演练预览 (Dry-Run) 报告')).toBeInTheDocument();
  });

  it('disables preview and execute buttons while runningDedupe is true', () => {
    render(<DedupeModalHarness initialRunning />);

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('button', { name: /计算中.../ })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: /启动中.../ })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '后台运行并关闭' })).toBeEnabled();
  });

  it('skips write-access recomputation when closed and across activeJobs poll ticks while open', () => {
    const drives = [makeDrive({ drive_id: 'drv-1' })];
    const accounts = [makeAccount({ id: 'acc-1' })];
    const pools = [makePool({ id: 'pool-1', name: 'Write Pool', account_ids: ['acc-1'] })];
    const accountDriveRoles: AccountDriveRole[] = [];

    const writeAccessSpy = vi.spyOn(dedupeWriteAccess, 'resolveDedupeWriteAccess');

    const makeCtrl = (showDedupeModal: boolean, activeJobs: ActiveJob[]) =>
      ({
        drives,
        accounts,
        pools,
        accountDriveRoles,
        activeJobs,
        dupDriveId: 'drv-1',
        showDedupeModal,
        setShowDedupeModal: vi.fn(),
        dedupeOpts: DEFAULT_DEDUPE_OPTS,
        setDedupeOpts: vi.fn(),
        runningDedupe: false,
        dedupeReport: null,
        setDedupeReport: vi.fn(),
        openEditDriveModal: vi.fn(),
        controlDriveJob: vi.fn().mockResolvedValue(undefined),
        runDedupeAction: vi.fn().mockResolvedValue(undefined),
      }) as unknown as DriveTreeController;

    try {
      const { rerender } = render(<DriveDedupeModal ctrl={makeCtrl(false, [])} />);
      expect(writeAccessSpy).toHaveBeenCalledTimes(0);

      rerender(
        <DriveDedupeModal ctrl={makeCtrl(true, [makeDedupeJob({ processed: 40, total: 100 })])} />
      );
      expect(writeAccessSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText(/进度 40% · 40\/100/)).toBeInTheDocument();

      rerender(
        <DriveDedupeModal ctrl={makeCtrl(true, [makeDedupeJob({ processed: 75, total: 100 })])} />
      );
      expect(writeAccessSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText(/进度 75% · 75\/100/)).toBeInTheDocument();

      rerender(
        <DriveDedupeModal ctrl={makeCtrl(false, [makeDedupeJob({ processed: 90, total: 100 })])} />
      );
      expect(writeAccessSpy).toHaveBeenCalledTimes(1);
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    } finally {
      vi.restoreAllMocks();
    }
  });

  it('links toggle switches to descriptions via aria-describedby and passes axe audit', async () => {
    render(<DedupeModalHarness initialReport={makeReport()} />);

    const dialog = screen.getByRole('dialog');
    const mergeSwitch = within(dialog).getByRole('switch', { name: '合并同名文件夹' });
    const describedById = mergeSwitch.getAttribute('aria-describedby');
    expect(describedById).toBeTruthy();
    const descEl = describedById ? document.getElementById(describedById) : null;
    expect(descEl).not.toBeNull();
    expect(descEl?.textContent).toContain('同名目录');

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('blocks execution when bound pool accounts only have viewer role on the drive', () => {
    const drive = makeDrive({
      drive_id: 'drv-viewer',
      account_id: 'acc-ro',
      pool_id: 'pool-viewer',
    });
    const accounts = [
      makeAccount({ id: 'acc-ro', name: 'RO Owner', read_only_lock: true }),
      makeAccount({ id: 'acc-sa', name: 'Viewer SA', auth_type: 'service_account' }),
    ];
    const pools = [makePool({ id: 'pool-viewer', name: 'Viewer Pool', account_ids: ['acc-sa'] })];
    const accountDriveRoles: AccountDriveRole[] = [
      {
        account_id: 'acc-sa',
        drive_id: 'drv-viewer',
        role: 'reader',
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        checked_at: '2026-01-01T00:00:00Z',
        error: '',
      },
    ];

    render(
      <DedupeModalHarness
        drives={[drive]}
        accounts={accounts}
        pools={pools}
        accountDriveRoles={accountDriveRoles}
        initialReport={makeReport({ drive_id: 'drv-viewer' })}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('button', { name: /确认执行整合/ })).toBeDisabled();
  });
});
