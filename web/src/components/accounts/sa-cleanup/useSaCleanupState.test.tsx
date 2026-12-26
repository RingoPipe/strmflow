import React from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type { SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { useSaCleanupState, type SaCleanupFlowProps } from './useSaCleanupState';
import { registerJobPollTrigger } from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';

function makeCleanupReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 120,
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

const driveAdmin = makeAccount({
  id: 'acc-drive',
  name: 'Drive Admin',
  email: 'drive@example.com',
  auth_type: 'oauth',
  oauth_scopes: 'https://www.googleapis.com/auth/drive',
});

const gcpAdmin = makeAccount({
  id: 'acc-gcp',
  name: 'GCP Admin',
  email: 'gcp@example.com',
  auth_type: 'oauth',
  oauth_scopes:
    'https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/cloud-platform',
  read_only_lock: true,
});

const orgAdmin = makeAccount({
  id: 'acc-org',
  name: 'Org Group Admin',
  email: 'org@example.com',
  auth_type: 'oauth',
  oauth_scopes: 'https://www.googleapis.com/auth/admin.directory.group',
});

const sa1 = makeAccount({
  id: 'sa-1',
  name: 'sf-sa-01',
  email: 'sf-sa-01@proj.iam.gserviceaccount.com',
  auth_type: 'service_account',
  sa_project_id: 'proj',
});

const sa2 = makeAccount({
  id: 'sa-2',
  name: 'sf-sa-02',
  email: 'sf-sa-02@proj.iam.gserviceaccount.com',
  auth_type: 'service_account',
  sa_project_id: 'proj',
});

const boundDrive = makeDrive({
  drive_id: 'drv-bound',
  drive_name: 'Bound Media TD',
  is_team_drive: true,
  pool_id: 'pool-1',
});

const unboundDrive = makeDrive({
  drive_id: 'drv-other',
  drive_name: 'Other TD',
  is_team_drive: true,
  pool_id: undefined,
});

const rootDrive = makeDrive({
  drive_id: 'root',
  drive_name: 'Root Drive',
  is_team_drive: true,
});

const personalDrive = makeDrive({
  drive_id: 'drv-personal',
  drive_name: 'My Drive',
  is_team_drive: false,
});

const mainPool = makePool({
  id: 'pool-1',
  name: 'Main SA Pool',
  account_ids: ['sa-1', 'sa-2'],
});

const secondPool = makePool({
  id: 'pool-2',
  name: 'Backup Pool',
  account_ids: ['sa-2'],
});

function Wrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makePoolProps(overrides: Partial<SaCleanupFlowProps> = {}): SaCleanupFlowProps {
  return {
    targetMode: 'pool',
    pool: mainPool,
    accounts: [gcpAdmin, driveAdmin, orgAdmin, sa1, sa2],
    pools: [mainPool, secondPool],
    drives: [boundDrive, unboundDrive, rootDrive, personalDrive],
    onCleaned: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

function makeDirectProps(overrides: Partial<SaCleanupFlowProps> = {}): SaCleanupFlowProps {
  return {
    targetMode: 'direct_sas',
    selectedSas: [sa1, sa2],
    accounts: [gcpAdmin, driveAdmin, orgAdmin, sa1, sa2],
    pools: [mainPool, secondPool],
    drives: [boundDrive, unboundDrive, rootDrive, personalDrive],
    onCleaned: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('useSaCleanupState', () => {
  it('initializes defaults properly for pool mode and excludes root/personal drives', () => {
    const listFreeSpy = vi.spyOn(accountsApi, 'listFreeGroups');
    const props = makePoolProps();
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    expect(result.current.isPoolMode).toBe(true);
    expect(result.current.revokeDrive).toBe(true);
    expect(result.current.deleteGcpSas).toBe(false);
    expect(result.current.deleteLocalSas).toBe(false);
    expect(result.current.deletePool).toBe(false);
    expect(result.current.driveAdminId).toBe('acc-drive');
    expect(result.current.gcpAccountId).toBe('acc-gcp');
    expect(result.current.orgGroupAdminId).toBe('acc-org');
    expect(result.current.sharedDrives.map((d) => d.drive_id)).toEqual(['drv-bound', 'drv-other']);
    // Prefers drives bound to the target pool
    expect(result.current.selectedDriveIds).toEqual(['drv-bound']);
    expect(result.current.affectedPools).toEqual([]);
    expect(listFreeSpy).not.toHaveBeenCalled();
  });

  it('falls back to all shared drives in pool mode when no drive is bound to the pool', () => {
    const props = makePoolProps({
      drives: [unboundDrive, rootDrive, personalDrive],
    });
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    expect(result.current.selectedDriveIds).toEqual(['drv-other']);
  });

  it('initializes direct_sas mode, computes affected pools and SA emails, and loads free groups', async () => {
    const listFreeSpy = vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValueOnce([
      {
        email: 'media@googlegroups.com',
        drive_names: ['Bound Media TD'],
        source: 'drive',
        manage_url: 'https://groups.google.com/g/media/members',
      },
    ]);

    const props = makeDirectProps();
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    expect(result.current.isPoolMode).toBe(false);
    expect(result.current.deleteGcpSas).toBe(true);
    expect(result.current.deleteLocalSas).toBe(true);
    expect(result.current.affectedPools.map((p) => p.id)).toEqual(['pool-1', 'pool-2']);
    expect(result.current.saEmailsText).toBe(
      'sf-sa-01@proj.iam.gserviceaccount.com\nsf-sa-02@proj.iam.gserviceaccount.com'
    );

    await waitFor(() => {
      expect(result.current.freeGroups).toHaveLength(1);
    });
    expect(listFreeSpy).toHaveBeenCalledWith('acc-drive');
    expect(result.current.freeGroupsError).toBeNull();

    // Clearing driveAdminId resets freeGroups and freeGroupsError
    act(() => {
      result.current.setDriveAdminId('');
    });
    expect(result.current.freeGroups).toEqual([]);
    expect(result.current.freeGroupsError).toBeNull();
  });

  it('derives free Google Group detection and manage URL from groupEmail', () => {
    const props = makePoolProps();
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    expect(result.current.isFreeGroupEmailInput).toBe(false);
    expect(result.current.freeGroupManageUrl).toBe('https://groups.google.com/my-groups');

    act(() => {
      result.current.setGroupEmail('  Media-Pool@GoogleGroups.com  ');
    });
    expect(result.current.isFreeGroupEmailInput).toBe(true);
    expect(result.current.freeGroupManageUrl).toBe(
      'https://groups.google.com/g/media-pool/members'
    );

    act(() => {
      result.current.setGroupEmail('@googlegroups.com');
    });
    expect(result.current.isFreeGroupEmailInput).toBe(true);
    expect(result.current.freeGroupManageUrl).toBe('https://groups.google.com/my-groups');
  });

  it('handles handleLoadOrgGroups validation, empty result, success, and errors', async () => {
    const props = makePoolProps();
    const listOrgSpy = vi.spyOn(accountsApi, 'listOrgGroups');
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    // Empty account ID
    await act(async () => {
      await result.current.handleLoadOrgGroups('');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请先选择域名群组管理员账号' })
    );
    expect(listOrgSpy).not.toHaveBeenCalled();

    // Empty list
    listOrgSpy.mockResolvedValueOnce([]);
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.orgGroups).toEqual([]);
    expect(result.current.loadingOrgGroups).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）',
      })
    );

    // Non-empty list
    listOrgSpy.mockResolvedValueOnce([
      { email: 'sa-group@example.com', name: 'SA Group', direct_members_count: 10 },
    ]);
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.orgGroups).toHaveLength(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已读取 1 个域名群组' })
    );

    // Error
    listOrgSpy.mockRejectedValueOnce(new Error('Directory API forbidden'));
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.loadingOrgGroups).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Directory API forbidden' })
    );
  });

  it('enforces all pool cleanup stage validation guards before calling API', async () => {
    const cleanupSpy = vi.spyOn(accountsApi, 'cleanupSaProvision');
    const props = makePoolProps();
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    // 1. No stages enabled
    act(() => {
      result.current.setRevokeDrive(false);
    });
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '请至少勾选 1 个清理阶段' })
    );

    // 2. Stage 1 enabled without driveAdminId
    act(() => {
      result.current.setRevokeDrive(true);
      result.current.setDriveAdminId('');
    });
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '共享盘收回：请选择共享盘管理员账号' })
    );

    // 3. Stage 1 enabled without selectedDriveIds
    act(() => {
      result.current.setDriveAdminId('acc-drive');
      result.current.setSelectedDriveIds([]);
    });
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '共享盘收回：请至少勾选 1 个目标共享盘' })
    );

    // 4. Stage 2 org group enabled without groupEmail
    act(() => {
      result.current.setSelectedDriveIds(['drv-bound']);
      result.current.setRemoveOrgMembers(true);
      result.current.setGroupEmail('   ');
    });
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({
        type: 'error',
        text: '域名群组清理：请选择域名群组管理员账号并填写群组邮箱',
      })
    );

    // 5. Stage 3 GCP enabled without gcpAccountId
    act(() => {
      result.current.setRemoveOrgMembers(false);
      result.current.setDeleteGcpSas(true);
      result.current.setGcpAccountId('');
    });
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: 'GCP 云端 SA 清理：请选择 GCP 建号账号' })
    );

    // 6. Execute without prior dry-run preview
    act(() => {
      result.current.setDeleteGcpSas(false);
    });
    await act(async () => {
      await result.current.handleExecute();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '请先执行 Dry-Run 预览并核对匹配清单' })
    );

    expect(cleanupSpy).not.toHaveBeenCalled();
  });

  it('runs pool dry-run preview, confirmation execute, onCleaned, onPoolDeleted, and busy callbacks', async () => {
    const user = userEvent.setup();
    const onCleaned = vi.fn().mockResolvedValue(undefined);
    const onPoolDeleted = vi.fn();
    const onBusyChange = vi.fn();

    const previewReport = makeCleanupReport({
      dry_run: true,
      total_matched: 4,
      drive_matched: 1,
      org_group_email: 'sa-team@example.com',
      org_group_members_matched: 1,
      org_group_will_delete: true,
      gcp_sas_matched: 1,
      local_sas_matched: 1,
      pool_will_delete: true,
    });
    const executeReport = makeCleanupReport({
      dry_run: false,
      total_matched: 4,
      total_executed: 4,
      pool_deleted: true,
      errors: [],
    });

    let resolvePreview!: (report: SaCleanupReport) => void;
    const cleanupSpy = vi
      .spyOn(accountsApi, 'cleanupSaProvision')
      .mockImplementationOnce(
        () =>
          new Promise<SaCleanupReport>((resolve) => {
            resolvePreview = resolve;
          })
      )
      .mockResolvedValueOnce(executeReport);

    const props = makePoolProps({ onCleaned, onPoolDeleted, onBusyChange });
    const { result, unmount } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    act(() => {
      result.current.setGroupEmail('  sa-team@example.com  ');
      result.current.setRemoveOrgMembers(true);
      result.current.setDeleteOrgGroup(true);
      result.current.setDeleteGcpSas(true);
      result.current.setDeleteLocalSas(true);
      result.current.setDeletePool(true);
    });

    // Step 1: Dry-Run preview
    let previewPromise!: Promise<void>;
    act(() => {
      previewPromise = result.current.handlePreview();
    });
    expect(onBusyChange).toHaveBeenCalledWith(true);

    await act(async () => {
      resolvePreview(previewReport);
      await previewPromise;
    });

    expect(cleanupSpy).toHaveBeenNthCalledWith(1, {
      dry_run: true,
      pool_id: 'pool-1',
      revoke_drive_permissions: true,
      drive_admin_account_id: 'acc-drive',
      drive_ids: ['drv-bound'],
      group_email: 'sa-team@example.com',
      remove_from_org_group: true,
      delete_org_group: true,
      org_group_account_id: 'acc-org',
      delete_gcp_sas: true,
      gcp_account_id: 'acc-gcp',
      delete_local_sas: true,
      delete_pool: true,
    });
    expect(result.current.report).toEqual(previewReport);
    expect(result.current.busy).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: 'Dry-Run 预览完成：共匹配 4 项待清理（尚未改动任何数据）',
      })
    );
    expect(onBusyChange).toHaveBeenCalledWith(true);
    expect(onBusyChange).toHaveBeenCalledWith(false);

    // Step 2a: Open confirmation dialog and cancel -> does not execute
    let confirmPromise!: Promise<void>;
    act(() => {
      confirmPromise = result.current.handleConfirmPoolExecute();
    });
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('执行号池清理');
    expect(dialog).toHaveTextContent('收回共享盘权限 1 条');
    expect(dialog).toHaveTextContent('域名群组移出 SA 1 个');
    expect(dialog).toHaveTextContent('永久删除域名群组 sa-team@example.com');
    expect(dialog).toHaveTextContent('删除 GCP 云端 SA 1 个');
    expect(dialog).toHaveTextContent('删除本地 SA 记录 1 个');
    expect(dialog).toHaveTextContent('删除号池「Main SA Pool」');
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await confirmPromise;
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(1);

    // Step 2b: Open confirmation dialog and confirm -> executes cleanup
    act(() => {
      confirmPromise = result.current.handleConfirmPoolExecute();
    });
    await screen.findByRole('dialog');
    await user.click(screen.getByRole('button', { name: '确认清理' }));
    await act(async () => {
      await confirmPromise;
    });

    expect(cleanupSpy).toHaveBeenCalledTimes(2);
    expect(cleanupSpy).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ dry_run: false, pool_id: 'pool-1' })
    );
    expect(result.current.report).toEqual(executeReport);
    expect(onCleaned).toHaveBeenCalledTimes(1);
    expect(onPoolDeleted).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '清理完成：共执行 4 / 4 项' })
    );

    unmount();
    expect(onBusyChange).toHaveBeenLastCalledWith(false);
  });

  it('suppresses org group flags for free @googlegroups.com emails and reports partial errors on execute', async () => {
    const cleanupSpy = vi
      .spyOn(accountsApi, 'cleanupSaProvision')
      .mockResolvedValueOnce(makeCleanupReport({ dry_run: true, total_matched: 2 }))
      .mockResolvedValueOnce(
        makeCleanupReport({
          dry_run: false,
          total_matched: 2,
          total_executed: 1,
          pool_deleted: false,
          errors: ['permission 403'],
        })
      );

    const onPoolDeleted = vi.fn();
    const props = makePoolProps({ onPoolDeleted });
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    act(() => {
      result.current.setGroupEmail('free-pool@googlegroups.com');
      result.current.setRemoveOrgMembers(true);
      result.current.setDeleteOrgGroup(true);
    });

    await act(async () => {
      await result.current.handlePreview();
    });

    expect(cleanupSpy).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        group_email: 'free-pool@googlegroups.com',
        remove_from_org_group: false,
        delete_org_group: false,
        org_group_account_id: '',
      })
    );

    await act(async () => {
      await result.current.handleExecute();
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '清理结束：已执行 1 项，含 1 条告警或错误' })
    );
    expect(onPoolDeleted).not.toHaveBeenCalled();
  });

  it('reports pool cleanup API failure and resets busy state', async () => {
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockRejectedValueOnce(new Error('Drive API 500'));
    const props = makePoolProps();
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    await act(async () => {
      await result.current.handlePreview();
    });

    expect(result.current.busy).toBe('');
    expect(result.current.report).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Drive API 500' })
    );
  });

  it('handles direct SA preview, confirmation execute, cancellation, and errors', async () => {
    const user = userEvent.setup();
    const onCleaned = vi.fn().mockResolvedValue(undefined);
    vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);

    const previewReport = makeCleanupReport({ dry_run: true, total_matched: 2 });
    const executeReport = makeCleanupReport({
      dry_run: false,
      drive_revoked: 2,
      org_group_members_removed: 1,
      gcp_sas_deleted: 2,
      local_sas_deleted: 2,
    });

    const cleanupSpy = vi
      .spyOn(accountsApi, 'cleanupSaProvision')
      .mockResolvedValueOnce(previewReport)
      .mockResolvedValueOnce(executeReport)
      .mockRejectedValueOnce(new Error('Preview failed'))
      .mockRejectedValueOnce(new Error('Execute failed'));

    const props = makeDirectProps({ onCleaned });
    const { result } = renderHook(() => useSaCleanupState(props), { wrapper: Wrapper });

    // Preview
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(cleanupSpy).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        dry_run: true,
        pool_id: '',
        account_ids: ['sa-1', 'sa-2'],
        delete_org_group: false,
        delete_pool: false,
      })
    );
    expect(result.current.report).toEqual(previewReport);

    // Execute cancelled
    let execPromise!: Promise<void>;
    act(() => {
      execPromise = result.current.handleExecute();
    });
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('执行 SA 联动清理');
    expect(dialog).toHaveTextContent('确认对所选 2 个 SA 执行联动清理');
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await execPromise;
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(1);

    // Execute confirmed
    act(() => {
      execPromise = result.current.handleExecute();
    });
    await screen.findByRole('dialog');
    await user.click(screen.getByRole('button', { name: '确认清理' }));
    await act(async () => {
      await execPromise;
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(2);
    expect(result.current.report).toEqual(executeReport);
    expect(onCleaned).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '联动清理完成：收回共享盘 2、移出群组 1、删 GCP SA 2、删本地 SA 2',
      })
    );

    // Preview error
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Preview failed' })
    );
    expect(result.current.busy).toBe('');

    // Execute error
    act(() => {
      execPromise = result.current.handleExecute();
    });
    await screen.findByRole('dialog');
    await user.click(screen.getByRole('button', { name: '确认清理' }));
    await act(async () => {
      await execPromise;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Execute failed' })
    );
    expect(result.current.busy).toBe('');
  });

  it('tracks active job polling and elapsed seconds in pool mode and resets when done', async () => {
    vi.useFakeTimers();
    let resolveCleanup!: (report: SaCleanupReport) => void;
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockImplementationOnce(
      () =>
        new Promise<SaCleanupReport>((resolve) => {
          resolveCleanup = resolve;
        })
    );

    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    const provisionJob: ActiveJob = {
      id: 'job-1',
      kind: 'sa_provision',
      target_id: 'pool-1',
      target_name: 'Main SA Pool',
      action_label: '号池清理',
      phase: '收回共享盘权限',
      processed: 2,
      total: 5,
      started_at: '2026-01-01T00:00:00Z',
    };

    const { result, rerender } = renderHook(
      ({ activeJobs }: { activeJobs: ActiveJob[] }) =>
        useSaCleanupState(
          makePoolProps({
            activeJobs,
          })
        ),
      {
        wrapper: Wrapper,
        initialProps: { activeJobs: [] as ActiveJob[] },
      }
    );

    let previewPromise!: Promise<void>;
    act(() => {
      previewPromise = result.current.handlePreview();
    });

    expect(result.current.busy).toBe('preview');
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);

    // Feed active job & advance timer
    rerender({ activeJobs: [provisionJob] });
    expect(result.current.activeJob).toEqual(provisionJob);

    act(() => {
      vi.advanceTimersByTime(2100);
    });
    expect(result.current.elapsedSec).toBeGreaterThanOrEqual(2);

    // Complete cleanup
    await act(async () => {
      resolveCleanup(makeCleanupReport({ dry_run: true }));
      await previewPromise;
    });

    expect(result.current.busy).toBe('');
    expect(result.current.activeJob).toBeNull();
  });

  it('polls sa_cleanup job in direct mode only during execute and preserves last hit until finished', async () => {
    vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);
    let resolveExec!: (report: SaCleanupReport) => void;
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockImplementationOnce(
      () =>
        new Promise<SaCleanupReport>((resolve) => {
          resolveExec = resolve;
        })
    );

    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    const cleanupJob: ActiveJob = {
      id: 'job-2',
      kind: 'sa_cleanup',
      target_id: 'direct-sas',
      target_name: '2 SAs',
      action_label: 'SA 联动清理',
      phase: '删除 GCP SA',
      processed: 1,
      total: 2,
      started_at: '2026-01-01T00:00:00Z',
    };

    const { result, rerender } = renderHook(
      ({ activeJobs }: { activeJobs: ActiveJob[] }) =>
        useSaCleanupState(
          makeDirectProps({
            activeJobs,
          })
        ),
      {
        wrapper: Wrapper,
        initialProps: { activeJobs: [] as ActiveJob[] },
      }
    );

    const user = userEvent.setup();
    let execPromise!: Promise<void>;
    act(() => {
      execPromise = result.current.handleExecute();
    });
    await screen.findByRole('dialog');
    await user.click(screen.getByRole('button', { name: '确认清理' }));

    await waitFor(() => {
      expect(result.current.busy).toBe('execute');
    });
    expect(onTriggerJobPoll).toHaveBeenCalled();

    rerender({ activeJobs: [cleanupJob] });
    expect(result.current.activeJob).toEqual(cleanupJob);

    // Job disappears transiently from poll response -> preserved while still executing
    rerender({ activeJobs: [] });
    expect(result.current.activeJob).toEqual(cleanupJob);

    // Finish execution -> activeJob cleared
    await act(async () => {
      resolveExec(makeCleanupReport({ dry_run: false }));
      await execPromise;
    });
    expect(result.current.busy).toBe('');
    expect(result.current.activeJob).toBeNull();
  });

  it('uses auto scrollIntoView behavior under prefers-reduced-motion: reduce and smooth otherwise', async () => {
    vi.useFakeTimers();
    const originalMatchMedia = window.matchMedia;
    const scrollIntoView = vi.fn();
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockResolvedValue(
      makeCleanupReport({ dry_run: true, total_matched: 2 })
    );

    try {
      Object.defineProperty(window, 'matchMedia', {
        writable: true,
        configurable: true,
        value: vi.fn().mockReturnValue({ matches: true }),
      });

      const { result } = renderHook(() => useSaCleanupState(makePoolProps()), {
        wrapper: Wrapper,
      });
      const resultNode = document.createElement('div');
      resultNode.scrollIntoView = scrollIntoView;
      (result.current.resultRef as { current: HTMLDivElement | null }).current = resultNode;

      await act(async () => {
        await result.current.handlePreview();
      });
      act(() => {
        vi.advanceTimersByTime(60);
      });
      expect(scrollIntoView).toHaveBeenLastCalledWith({ behavior: 'auto', block: 'nearest' });

      Object.defineProperty(window, 'matchMedia', {
        writable: true,
        configurable: true,
        value: vi.fn().mockReturnValue({ matches: false }),
      });

      await act(async () => {
        await result.current.handlePreview();
      });
      act(() => {
        vi.advanceTimersByTime(60);
      });
      expect(scrollIntoView).toHaveBeenLastCalledWith({ behavior: 'smooth', block: 'nearest' });
    } finally {
      Object.defineProperty(window, 'matchMedia', {
        writable: true,
        configurable: true,
        value: originalMatchMedia,
      });
    }
  });

  it('cancels in-flight listOrgGroups calls when handleOrgGroupAdminChange switches admin', async () => {
    let resolveGroups!: (
      list: { email: string; name: string; direct_members_count?: number }[]
    ) => void;
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(accountsApi, 'listOrgGroups').mockImplementation((_accId, opts) => {
      capturedSignal = opts?.signal;
      return new Promise((resolve) => {
        resolveGroups = resolve;
      });
    });

    const { result } = renderHook(() => useSaCleanupState(makePoolProps()), {
      wrapper: Wrapper,
    });

    let loadPromise!: Promise<void>;
    act(() => {
      loadPromise = result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.loadingOrgGroups).toBe(true);
    expect(capturedSignal?.aborted).toBe(false);

    act(() => {
      result.current.handleOrgGroupAdminChange('acc-drive');
    });
    expect(capturedSignal?.aborted).toBe(true);
    expect(result.current.orgGroupAdminId).toBe('acc-drive');
    expect(result.current.orgGroups).toEqual([]);
    expect(result.current.loadingOrgGroups).toBe(false);

    await act(async () => {
      resolveGroups([{ email: 'stale-group@example.com', name: 'Stale Group' }]);
      await loadPromise;
    });

    expect(result.current.orgGroups).toEqual([]);
    expect(getToasts()).toHaveLength(0);
  });

  it('reconciles driveAdminId, selectedDriveIds, orgGroupAdminId, and gcpAccountId when props change while preserving valid choices', () => {
    const fallbackAdmin = makeAccount({
      id: 'acc-fallback',
      name: 'Fallback Admin',
      email: 'fallback@example.com',
      auth_type: 'oauth',
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
    });
    const extraDrive = makeDrive({
      drive_id: 'drv-extra',
      drive_name: 'Extra TD',
      is_team_drive: true,
      pool_id: 'pool-2',
    });

    const { result, rerender } = renderHook(
      (props: SaCleanupFlowProps) => useSaCleanupState(props),
      {
        wrapper: Wrapper,
        initialProps: makePoolProps({
          accounts: [gcpAdmin, driveAdmin, orgAdmin, fallbackAdmin, sa1, sa2],
          drives: [boundDrive, unboundDrive, extraDrive],
        }),
      }
    );

    // User makes explicit valid choices
    act(() => {
      result.current.setDriveAdminId('acc-fallback');
      result.current.setOrgGroupAdminId('acc-org');
      result.current.setGcpAccountId('acc-gcp');
      result.current.setSelectedDriveIds(['drv-bound', 'drv-other']);
    });

    // Adding/reordering props without removing chosen items keeps valid choices intact
    rerender(
      makePoolProps({
        accounts: [fallbackAdmin, gcpAdmin, driveAdmin, orgAdmin, sa1, sa2],
        drives: [boundDrive, unboundDrive, extraDrive],
      })
    );
    expect(result.current.driveAdminId).toBe('acc-fallback');
    expect(result.current.orgGroupAdminId).toBe('acc-org');
    expect(result.current.gcpAccountId).toBe('acc-gcp');
    expect(result.current.selectedDriveIds).toEqual(['drv-bound', 'drv-other']);

    // Removing selected accounts and one selected drive reconciles cleanly
    rerender(
      makePoolProps({
        accounts: [driveAdmin, sa1, sa2],
        drives: [unboundDrive, extraDrive],
      })
    );
    expect(result.current.driveAdminId).toBe('acc-drive');
    expect(result.current.orgGroupAdminId).toBe('');
    expect(result.current.gcpAccountId).toBe('');
    expect(result.current.selectedDriveIds).toEqual(['drv-other']);

    // Removing all remaining selected drives falls back to remaining shared drives
    rerender(
      makePoolProps({
        accounts: [driveAdmin, sa1, sa2],
        drives: [extraDrive],
      })
    );
    expect(result.current.selectedDriveIds).toEqual(['drv-extra']);

    // Switching pool resets selectedDriveIds to the new pool's bound drives
    rerender(
      makePoolProps({
        pool: secondPool,
        accounts: [driveAdmin, sa1, sa2],
        drives: [unboundDrive, extraDrive],
      })
    );
    expect(result.current.selectedDriveIds).toEqual(['drv-extra']);
  });

  it('cancels in-flight org group loading and clears orgGroups cleanly under React.StrictMode when selected admin is removed', async () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let resolveGroups!: (
      list: { email: string; name: string; direct_members_count?: number }[]
    ) => void;
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(accountsApi, 'listOrgGroups').mockImplementation((_accId, opts) => {
      capturedSignal = opts?.signal;
      return new Promise((resolve) => {
        resolveGroups = resolve;
      });
    });

    function StrictWrapper({ children }: { children: React.ReactNode }) {
      return (
        <React.StrictMode>
          <ConfirmProvider>{children}</ConfirmProvider>
        </React.StrictMode>
      );
    }

    const { result, rerender } = renderHook(
      (props: SaCleanupFlowProps) => useSaCleanupState(props),
      {
        wrapper: StrictWrapper,
        initialProps: makePoolProps(),
      }
    );

    act(() => {
      result.current.setOrgGroups([{ email: 'existing@example.com', name: 'Existing' }]);
    });

    let loadPromise!: Promise<void>;
    act(() => {
      loadPromise = result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.loadingOrgGroups).toBe(true);
    expect(capturedSignal?.aborted).toBe(false);

    // Removing the currently selected org group admin cancels the request and clears groups
    rerender(
      makePoolProps({
        accounts: [driveAdmin, gcpAdmin, sa1, sa2],
      })
    );

    expect(capturedSignal?.aborted).toBe(true);
    expect(result.current.orgGroupAdminId).toBe('');
    expect(result.current.orgGroups).toEqual([]);
    expect(result.current.loadingOrgGroups).toBe(false);

    await act(async () => {
      resolveGroups([{ email: 'stale@example.com', name: 'Stale' }]);
      await loadPromise;
    });

    expect(result.current.orgGroups).toEqual([]);
    expect(getToasts()).toHaveLength(0);
    expect(consoleErrorSpy).not.toHaveBeenCalled();
  });

  it('resets stale cleanup report when selectedSas changes in direct_sas mode', async () => {
    const listFreeSpy = vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);
    const { result, rerender } = renderHook(
      (props: SaCleanupFlowProps) => useSaCleanupState(props),
      {
        wrapper: Wrapper,
        initialProps: makeDirectProps({ selectedSas: [sa1] }),
      }
    );

    await waitFor(() => {
      expect(listFreeSpy).toHaveBeenCalledTimes(1);
    });

    act(() => {
      result.current.setReport(makeCleanupReport({ total_matched: 2 }));
    });
    expect(result.current.report?.total_matched).toBe(2);

    rerender(makeDirectProps({ selectedSas: [sa1, sa2] }));
    expect(result.current.report).toBeNull();
  });
});
