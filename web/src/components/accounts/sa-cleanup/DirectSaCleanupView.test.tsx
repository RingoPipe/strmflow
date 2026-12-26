import React from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type { SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import { DirectSaCleanupView } from './DirectSaCleanupView';
import type { SaCleanupController } from './useSaCleanupState';

function makeReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 85,
    total_matched: 4,
    total_executed: 0,
    drive_matched: 2,
    drive_revoked: 0,
    drive_items: [],
    is_free_google_group: false,
    free_group_manage_url: '',
    org_group_email: '',
    org_group_members_matched: 1,
    org_group_members_removed: 0,
    org_group_members: [],
    org_group_will_delete: false,
    org_group_deleted: false,
    gcp_sas_matched: 1,
    gcp_sas_deleted: 0,
    gcp_sas: [],
    local_sas_matched: 2,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [{ stage: 'drive_perms', ok: true, message: '匹配 2 条共享盘权限' }],
    errors: [],
    ...overrides,
  };
}

function makeController(overrides: Partial<SaCleanupController> = {}): SaCleanupController {
  const oauthAdmin = makeAccount({
    id: 'acc-1',
    name: 'Drive Admin',
    email: 'admin@example.com',
    read_only_lock: false,
  });
  const readonlyAdmin = makeAccount({
    id: 'acc-2',
    name: 'Readonly OAuth',
    email: 'ro@example.com',
    read_only_lock: true,
  });
  const sa1 = makeAccount({
    id: 'sa-1',
    name: 'sf-sa-01',
    email: 'sf-sa-01@proj.iam.gserviceaccount.com',
    auth_type: 'service_account',
  });
  const sa2 = makeAccount({
    id: 'sa-2',
    name: 'sf-sa-02',
    email: 'sf-sa-02@proj.iam.gserviceaccount.com',
    auth_type: 'service_account',
  });

  return {
    isPoolMode: false,
    pool: undefined,
    selectedSas: [sa1, sa2],
    oauthAccounts: [oauthAdmin, readonlyAdmin],
    sharedDrives: [
      makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD' }),
      makeDrive({ drive_id: 'drv-2', drive_name: 'Anime TD' }),
    ],
    affectedPools: [makePool({ id: 'pool-1', name: '主力并发池' })],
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
    orgGroupAdminId: '',
    setOrgGroupAdminId: vi.fn(),
    handleOrgGroupAdminChange: vi.fn(),
    orgGroups: [],
    setOrgGroups: vi.fn(),
    loadingOrgGroups: false,
    freeGroups: [],
    freeGroupsError: null,
    deleteGcpSas: true,
    setDeleteGcpSas: vi.fn(),
    gcpAccountId: 'acc-1',
    setGcpAccountId: vi.fn(),
    deleteLocalSas: true,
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
    saEmailsText: 'sf-sa-01@proj.iam.gserviceaccount.com\nsf-sa-02@proj.iam.gserviceaccount.com',
    fieldErrors: {},
    handleLoadOrgGroups: vi.fn().mockResolvedValue(undefined),
    handlePreview: vi.fn().mockResolvedValue(undefined),
    handleExecute: vi.fn().mockResolvedValue(undefined),
    handleConfirmPoolExecute: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

describe('DirectSaCleanupView', () => {
  it('renders selected SA summary, affected pools hint, copy button, and all 4 stages', async () => {
    const user = userEvent.setup();
    const ctrl = makeController();
    render(<DirectSaCleanupView ctrl={ctrl} />);

    expect(screen.getByText(/待清理目标：2 个 Service Account/)).toBeInTheDocument();
    expect(screen.getByText(/将同步从号池「主力并发池」自动移出/)).toBeInTheDocument();
    expect(screen.getByText('sf-sa-01')).toBeInTheDocument();
    expect(screen.getByText('sf-sa-02')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /复制邮箱清单/ })).toBeInTheDocument();

    // Stage 1 controls: drive admin select shows readonly marker, drive checkboxes toggle
    expect(screen.getByText('Readonly OAuth (ro@example.com) [只读锁]')).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('共享盘管理员'), 'acc-2');
    expect(ctrl.setDriveAdminId).toHaveBeenCalledWith('acc-2');

    // Stage 3 GCP account select
    await user.selectOptions(screen.getByLabelText('GCP 建号账号'), 'acc-2');
    expect(ctrl.setGcpAccountId).toHaveBeenCalledWith('acc-2');

    // Stage 2 master toggle
    await user.click(screen.getByLabelText('从群组移出所选 SA'));
    expect(ctrl.setRemoveOrgMembers).toHaveBeenCalledWith(true);

    const animeCheckbox = screen.getByLabelText('Anime TD');
    expect(animeCheckbox).not.toBeChecked();
    await user.click(animeCheckbox);
    expect(ctrl.setSelectedDriveIds).toHaveBeenCalledWith(['drv-1', 'drv-2']);
    expect(ctrl.setReport).toHaveBeenCalledWith(null);

    const moviesCheckbox = screen.getByLabelText('Movies TD');
    expect(moviesCheckbox).toBeChecked();
    await user.click(moviesCheckbox);
    expect(ctrl.setSelectedDriveIds).toHaveBeenCalledWith([]);

    // Toggle stage 1 off
    await user.click(screen.getByLabelText('收回共享盘直加权限'));
    expect(ctrl.setRevokeDrive).toHaveBeenCalledWith(false);

    // Toggle stage 3 & 4
    await user.click(screen.getByLabelText('删除 GCP 云端 SA（保留项目）'));
    expect(ctrl.setDeleteGcpSas).toHaveBeenCalledWith(false);
    await user.click(screen.getByLabelText('删除本地 SA 并自动移出所有所属号池'));
    expect(ctrl.setDeleteLocalSas).toHaveBeenCalledWith(false);
  });

  it('renders stage 2 group controls, free group error alert, quick-fill chips, and org admin selector', async () => {
    const user = userEvent.setup();
    const ctrl = makeController({
      removeOrgMembers: true,
      groupEmail: 'sa@example.com',
      isFreeGroupEmailInput: false,
      freeGroupsError: 'List free groups timeout',
      freeGroups: [
        {
          email: 'team@googlegroups.com',
          drive_names: ['Movies TD'],
          source: 'drive',
          manage_url: 'https://groups.google.com/g/team/members',
        },
      ],
    });
    render(<DirectSaCleanupView ctrl={ctrl} />);

    expect(screen.getByRole('alert')).toHaveTextContent(
      '免费群组列表加载失败：List free groups timeout（仍可手动填写群组邮箱）'
    );

    // Quick-fill free group button & manual email input
    const groupEmailInput = screen.getByDisplayValue('sa@example.com');
    await user.type(groupEmailInput, 'x');
    expect(ctrl.setGroupEmail).toHaveBeenCalledWith('sa@example.comx');

    const freeGroupChip = screen.getByRole('button', { name: 'team@googlegroups.com' });
    expect(freeGroupChip).toHaveClass('inline-flex', 'items-center', 'min-h-6', 'min-w-6');
    await user.click(freeGroupChip);
    expect(ctrl.setGroupEmail).toHaveBeenCalledWith('team@googlegroups.com');
    expect(ctrl.setReport).toHaveBeenCalledWith(null);

    // Org group admin select is visible for non-free group email
    const selects = screen.getAllByRole('combobox');
    // Stage 1 admin select, Stage 2 org admin select, Stage 3 GCP admin select
    expect(selects).toHaveLength(3);
    await user.selectOptions(selects[1], 'acc-1');
    expect(ctrl.setOrgGroupAdminId).toHaveBeenCalledWith('acc-1');
  });

  it('hides org group admin select when groupEmail is a free @googlegroups.com address', () => {
    const ctrl = makeController({
      removeOrgMembers: true,
      groupEmail: 'team@googlegroups.com',
      isFreeGroupEmailInput: true,
    });
    render(<DirectSaCleanupView ctrl={ctrl} />);

    expect(screen.queryByText('-- 选择域名群组管理员 --')).not.toBeInTheDocument();
  });

  it('shows execute progress bar for both indeterminate and determinate activeJob states', () => {
    const { rerender } = render(
      <DirectSaCleanupView ctrl={makeController({ busy: 'execute', activeJob: null })} />
    );

    expect(screen.getByText('正在执行 SA 联动清理流...')).toBeInTheDocument();

    const activeJob: ActiveJob = {
      id: 'job-1',
      kind: 'sa_cleanup',
      target_id: 'direct-sas',
      target_name: '2 SAs',
      action_label: 'SA 联动清理',
      phase: '正在删除云端 SA',
      processed: 3,
      total: 4,
      started_at: '2026-01-01T00:00:00Z',
    };
    rerender(<DirectSaCleanupView ctrl={makeController({ busy: 'execute', activeJob })} />);

    expect(screen.getByText('正在删除云端 SA')).toBeInTheDocument();
    expect(screen.getByText('3 / 4')).toBeInTheDocument();
  });

  it('renders dry-run and executed report summaries, free group manage link, and step/error rows', () => {
    const dryRunReport = makeReport({
      dry_run: true,
      duration_ms: 85,
      is_free_google_group: true,
      org_group_email: 'team@googlegroups.com',
      free_group_manage_url: 'https://groups.google.com/g/team/members',
      errors: ['部分权限跳过'],
    });
    const { rerender } = render(
      <DirectSaCleanupView ctrl={makeController({ report: dryRunReport })} />
    );

    expect(
      screen.getByText('演练预览 (Dry-Run) 结果（尚未改动任何云端或本地数据）')
    ).toBeInTheDocument();
    expect(screen.getByText('耗时 85 ms')).toBeInTheDocument();
    expect(screen.getByText('匹配 2 条共享盘权限')).toBeInTheDocument();
    expect(screen.getByText('部分权限跳过')).toBeInTheDocument();

    const link = screen.getByRole('link', { name: /打开该群成员页/ });
    expect(link).toHaveAttribute('href', 'https://groups.google.com/g/team/members');
    expect(link).toHaveAttribute('target', '_blank');
    expect(link).toHaveAttribute('rel', 'noopener noreferrer');

    const executedReport = makeReport({
      dry_run: false,
      duration_ms: 420,
      drive_matched: 2,
      drive_revoked: 2,
      org_group_members_matched: 1,
      org_group_members_removed: 1,
      gcp_sas_matched: 2,
      gcp_sas_deleted: 2,
      local_sas_matched: 2,
      local_sas_deleted: 1,
      steps: [{ stage: 'local_sas', ok: true, message: '已删除 1 个本地 SA' }],
      errors: [],
    });
    rerender(<DirectSaCleanupView ctrl={makeController({ report: executedReport })} />);

    expect(screen.getByText('联动清理已执行完成')).toBeInTheDocument();
    expect(screen.getByText('耗时 420 ms')).toBeInTheDocument();
    expect(screen.getByText('1/2')).toBeInTheDocument();
    expect(screen.getByText('已删除 1 个本地 SA')).toBeInTheDocument();
  });

  it('does not render free group manage link when report URL uses an unsafe protocol', () => {
    const unsafeReport = makeReport({
      dry_run: true,
      is_free_google_group: true,
      org_group_email: 'team@googlegroups.com',
      free_group_manage_url: 'javascript:alert(1)',
    });
    render(<DirectSaCleanupView ctrl={makeController({ report: unsafeReport })} />);

    expect(screen.queryByRole('link', { name: /打开该群成员页/ })).not.toBeInTheDocument();
  });
});
