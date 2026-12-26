import React from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type { SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import { PoolCleanupView } from './PoolCleanupView';
import type { SaCleanupController } from './useSaCleanupState';

function makeReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 1500,
    total_matched: 3,
    total_executed: 0,
    drive_matched: 2,
    drive_revoked: 0,
    drive_items: [],
    is_free_google_group: false,
    free_group_manage_url: '',
    org_group_email: '',
    org_group_members_matched: 0,
    org_group_members_removed: 0,
    org_group_members: [],
    org_group_will_delete: false,
    org_group_deleted: false,
    gcp_sas_matched: 1,
    gcp_sas_deleted: 0,
    gcp_sas: [],
    local_sas_matched: 0,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [],
    errors: [],
    ...overrides,
  };
}

function makeController(overrides: Partial<SaCleanupController> = {}): SaCleanupController {
  const admin = makeAccount({ id: 'acc-1', name: 'Drive Admin', email: 'admin@example.com' });
  const orgAdmin = makeAccount({ id: 'acc-2', name: 'Org Admin', email: 'org@example.com' });

  return {
    isPoolMode: true,
    pool: makePool({ id: 'pool-1', name: '主力并发池' }),
    selectedSas: [],
    oauthAccounts: [admin, orgAdmin],
    sharedDrives: [
      makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD' }),
      makeDrive({ drive_id: 'drv-2', drive_name: 'Anime TD' }),
    ],
    affectedPools: [],
    revokeDrive: true,
    setRevokeDrive: vi.fn(),
    driveAdminId: 'acc-1',
    setDriveAdminId: vi.fn(),
    selectedDriveIds: ['drv-1'],
    setSelectedDriveIds: vi.fn(),
    removeOrgMembers: false,
    setRemoveOrgMembers: vi.fn(),
    deleteOrgGroup: false,
    setDeleteOrgGroup: vi.fn(),
    groupEmail: '',
    setGroupEmail: vi.fn(),
    orgGroupAdminId: 'acc-2',
    setOrgGroupAdminId: vi.fn(),
    handleOrgGroupAdminChange: vi.fn(),
    orgGroups: [],
    setOrgGroups: vi.fn(),
    loadingOrgGroups: false,
    freeGroups: [],
    freeGroupsError: null,
    deleteGcpSas: false,
    setDeleteGcpSas: vi.fn(),
    gcpAccountId: 'acc-1',
    setGcpAccountId: vi.fn(),
    deleteLocalSas: false,
    setDeleteLocalSas: vi.fn(),
    deletePool: false,
    setDeletePool: vi.fn(),
    busy: '',
    report: null,
    setReport: vi.fn(),
    resultRef: React.createRef<HTMLDivElement>(),
    activeJob: null,
    elapsedSec: 0,
    isFreeGroupEmailInput: false,
    freeGroupManageUrl: 'https://groups.google.com/my-groups',
    saEmailsText: '',
    fieldErrors: {},
    handleLoadOrgGroups: vi.fn().mockResolvedValue(undefined),
    handlePreview: vi.fn().mockResolvedValue(undefined),
    handleExecute: vi.fn().mockResolvedValue(undefined),
    handleConfirmPoolExecute: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

describe('PoolCleanupView', () => {
  it('renders all 4 stages, toggles drive and stage checkboxes, and triggers org group loading', async () => {
    const user = userEvent.setup();
    const ctrl = makeController({
      deleteGcpSas: true,
      orgGroups: [
        { email: 'pool-a@example.com', name: 'Pool A', direct_members_count: 12 },
        { email: 'pool-b@example.com', name: 'Pool B' },
      ],
    });
    render(<PoolCleanupView ctrl={ctrl} />);

    expect(screen.getByText('Drive API · 免人机')).toBeInTheDocument();
    expect(screen.getByText('IAM API · 仅删用户自建 SA')).toBeInTheDocument();

    // Stage 1: toggle drive checkbox invokes functional updater & resets report
    await user.click(screen.getByLabelText('Anime TD'));
    expect(ctrl.setReport).toHaveBeenCalledWith(null);
    expect(ctrl.setSelectedDriveIds).toHaveBeenCalledTimes(1);
    const updater = vi.mocked(ctrl.setSelectedDriveIds).mock.calls[0][0] as (
      prev: string[]
    ) => string[];
    expect(updater(['drv-1'])).toEqual(['drv-1', 'drv-2']);
    expect(updater(['drv-1', 'drv-2'])).toEqual(['drv-1']);

    // Load org groups, switch org admin, and select org group chip
    await user.selectOptions(screen.getByLabelText('域名群组管理员'), 'acc-1');
    expect(ctrl.handleOrgGroupAdminChange).toHaveBeenCalledWith('acc-1');

    await user.click(screen.getByRole('button', { name: /读取群组/ }));
    expect(ctrl.handleLoadOrgGroups).toHaveBeenCalledWith('acc-2');

    await user.click(screen.getByRole('button', { name: 'pool-a@example.com (12人)' }));
    expect(ctrl.setGroupEmail).toHaveBeenCalledWith('pool-a@example.com');

    // Stage 2 org checkboxes
    await user.click(
      screen.getByLabelText('从该域名群组移出本号池 SA 成员（保留群组本身与人类群主）')
    );
    expect(ctrl.setRemoveOrgMembers).toHaveBeenCalledWith(true);

    await user.click(screen.getByLabelText('同时永久删除该域名群组本身'));
    expect(ctrl.setDeleteOrgGroup).toHaveBeenCalledWith(true);

    // Stage 4 local cleanup checkboxes
    await user.click(
      screen.getByLabelText('删除 StrmFlow 本地 SA 记录（自动跳过被其他号池或网盘主账号引用的 SA）')
    );
    expect(ctrl.setDeleteLocalSas).toHaveBeenCalledWith(true);

    await user.click(
      screen.getByLabelText('同步删除本号池分组（关联网盘自动解绑，不影响网盘本身）')
    );
    expect(ctrl.setDeletePool).toHaveBeenCalledWith(true);

    // Stage 1 admin select & Stage 3 GCP account select
    await user.selectOptions(screen.getByLabelText(/共享盘管理员/), 'acc-2');
    expect(ctrl.setDriveAdminId).toHaveBeenCalledWith('acc-2');

    await user.selectOptions(screen.getByLabelText(/GCP 建号账号/), 'acc-2');
    expect(ctrl.setGcpAccountId).toHaveBeenCalledWith('acc-2');

    // Stage 2 group email input
    await user.type(screen.getByPlaceholderText(/sa-pool@your-domain\.com/), 'g');
    expect(ctrl.setGroupEmail).toHaveBeenCalledWith('g');

    // Stage 1 and Stage 3 master toggles
    await user.click(screen.getByLabelText(/收回共享盘权限/));
    expect(ctrl.setRevokeDrive).toHaveBeenCalledWith(false);
    await user.click(screen.getByLabelText(/删除 GCP 云端 Service Account/));
    expect(ctrl.setDeleteGcpSas).toHaveBeenCalledWith(false);
  });

  it('switches stage 2 to free Google Group notice with external link when isFreeGroupEmailInput is true', () => {
    const ctrl = makeController({
      groupEmail: 'media@googlegroups.com',
      isFreeGroupEmailInput: true,
      freeGroupManageUrl: 'https://groups.google.com/g/media/members',
      orgGroupAdminId: '',
    });
    render(<PoolCleanupView ctrl={ctrl} />);

    // Load org groups button disabled when no orgGroupAdminId
    expect(screen.getByRole('button', { name: /读取群组/ })).toBeDisabled();

    // Free group link visible, org checkboxes hidden
    const link = screen.getByRole('link', { name: /打开免费群成员页/ });
    expect(link).toHaveAttribute('href', 'https://groups.google.com/g/media/members');
    expect(screen.queryByLabelText('同时永久删除该域名群组本身')).not.toBeInTheDocument();
  });

  it('gates execute button on dry-run report with matches and transitions to completed badge after execution', async () => {
    const user = userEvent.setup();
    const ctrl = makeController({ report: null });
    const { rerender } = render(<PoolCleanupView ctrl={ctrl} />);

    const previewBtn = screen.getByRole('button', { name: /演练预览 \(Dry-Run\)/ });
    const executeBtn = screen.getByRole('button', { name: /确认执行清理 \(0\)/ });
    expect(previewBtn).toBeEnabled();
    expect(executeBtn).toBeDisabled();

    await user.click(previewBtn);
    expect(ctrl.handlePreview).toHaveBeenCalledTimes(1);

    // Dry-run report with 0 matches -> execute stays disabled
    rerender(
      <PoolCleanupView
        ctrl={makeController({
          report: makeReport({ dry_run: true, total_matched: 0 }),
        })}
      />
    );
    expect(screen.getByRole('button', { name: /确认执行清理 \(0\)/ })).toBeDisabled();

    // Dry-run report with 3 matches -> execute enabled and calls handleConfirmPoolExecute
    const readyCtrl = makeController({
      report: makeReport({ dry_run: true, total_matched: 3 }),
    });
    rerender(<PoolCleanupView ctrl={readyCtrl} />);
    const readyExecBtn = screen.getByRole('button', { name: /确认执行清理 \(3\)/ });
    expect(readyExecBtn).toBeEnabled();
    await user.click(readyExecBtn);
    expect(readyCtrl.handleConfirmPoolExecute).toHaveBeenCalledTimes(1);

    // Executed cleanly -> replaces execute button with completed badge and renders detailed report
    rerender(
      <PoolCleanupView
        ctrl={makeController({
          report: makeReport({ dry_run: false, total_matched: 3, total_executed: 3, errors: [] }),
        })}
      />
    );
    expect(screen.getByText('本次清理已执行完毕 (3/3)')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /确认执行清理/ })).not.toBeInTheDocument();
    expect(screen.getByText(/清理完成，共执行 3 \/ 3 项/)).toBeInTheDocument();
  });

  it('renders busy progress panel for preview and execute with elapsed seconds and job progress', () => {
    const { rerender } = render(
      <PoolCleanupView
        ctrl={makeController({
          busy: 'preview',
          elapsedSec: 4,
          activeJob: null,
        })}
      />
    );

    expect(screen.getByRole('button', { name: /正在 Dry-Run 预览 \(4s\)/ })).toBeDisabled();
    expect(screen.getByText('正在扫描云端与本地待清理清单（只读 Dry-Run）…')).toBeInTheDocument();
    expect(screen.getByText('已耗时 4s')).toBeInTheDocument();

    const activeJob: ActiveJob = {
      id: 'job-1',
      kind: 'sa_provision',
      target_id: 'pool-1',
      target_name: '主力并发池',
      action_label: '号池清理',
      phase: '删除 GCP 云端 SA',
      processed: 6,
      total: 10,
      started_at: '2026-01-01T00:00:00Z',
    };
    rerender(
      <PoolCleanupView
        ctrl={makeController({
          busy: 'execute',
          elapsedSec: 12,
          activeJob,
        })}
      />
    );

    expect(screen.getByRole('button', { name: /正在执行云端清理 \(12s\)/ })).toBeDisabled();
    expect(screen.getByText('正在执行云端与本地清理，请勿关闭窗口…')).toBeInTheDocument();
    expect(screen.getByText('当前进度：删除 GCP 云端 SA')).toBeInTheDocument();
    expect(screen.getByText('已完成 6 / 10')).toBeInTheDocument();
    expect(screen.getByText('60%')).toBeInTheDocument();
  });
});
