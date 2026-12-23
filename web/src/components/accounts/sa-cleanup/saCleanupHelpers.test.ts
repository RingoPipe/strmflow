import { describe, expect, it } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type { SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import {
  buildDirectCleanupRequest,
  buildPoolCleanupFieldErrors,
  buildPoolCleanupRequest,
  buildPoolExecuteConfirmMessage,
  computeAffectedPools,
  computeInitialDriveIds,
  getFreeGroupManageUrl,
  getPoolCleanupValidationToast,
  hasAnyPoolCleanupStage,
  isFreeGoogleGroupEmail,
  matchCleanupActiveJob,
  reconcileAccountSelection,
  reconcileDriveSelection,
} from './saCleanupHelpers';

function makeReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 100,
    total_matched: 0,
    total_executed: 0,
    drive_matched: 0,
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
    gcp_sas_matched: 0,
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

describe('saCleanupHelpers', () => {
  it('detects free Google Group emails and builds manage URLs', () => {
    expect(isFreeGoogleGroupEmail('media@googlegroups.com')).toBe(true);
    expect(isFreeGoogleGroupEmail('  Media-Team@GoogleGroups.COM  ')).toBe(true);
    expect(isFreeGoogleGroupEmail('team@example.com')).toBe(false);

    expect(getFreeGroupManageUrl('  Media-Team@GoogleGroups.COM  ')).toBe(
      'https://groups.google.com/g/media-team/members'
    );
    expect(getFreeGroupManageUrl('@googlegroups.com')).toBe('https://groups.google.com/my-groups');
    expect(getFreeGroupManageUrl('team@example.com')).toBe('https://groups.google.com/my-groups');
  });

  it('computes affected pools and initial drive IDs', () => {
    const sa1 = makeAccount({ id: 'sa-1', auth_type: 'service_account' });
    const pool1 = makePool({ id: 'p-1', account_ids: ['sa-1'] });
    const pool2 = makePool({ id: 'p-2', account_ids: ['sa-2'] });

    expect(computeAffectedPools(true, [sa1], [pool1, pool2])).toEqual([]);
    expect(computeAffectedPools(false, [sa1], [pool1, pool2])).toEqual([pool1]);

    const d1 = makeDrive({ drive_id: 'd-1', pool_id: 'p-1' });
    const d2 = makeDrive({ drive_id: 'd-2', pool_id: undefined });

    expect(computeInitialDriveIds(true, pool1, [d1, d2])).toEqual(['d-1']);
    expect(computeInitialDriveIds(true, pool2, [d1, d2])).toEqual(['d-1', 'd-2']);
    expect(computeInitialDriveIds(false, pool1, [d1, d2])).toEqual(['d-1', 'd-2']);
  });

  it('reconciles account and drive selections cleanly', () => {
    const validAccounts = new Set(['acc-1', 'acc-2']);
    expect(reconcileAccountSelection('acc-2', validAccounts, 'acc-1', false)).toBe('acc-2');
    expect(reconcileAccountSelection('acc-removed', validAccounts, 'acc-1', false)).toBe('acc-1');
    expect(reconcileAccountSelection('', validAccounts, 'acc-1', false)).toBe('');
    expect(reconcileAccountSelection('', validAccounts, 'acc-1', true)).toBe('acc-1');

    const validDrives = new Set(['d-1', 'd-2']);
    const prev = ['d-1', 'd-2'];
    expect(reconcileDriveSelection(prev, validDrives, ['d-1'], false)).toBe(prev);
    expect(reconcileDriveSelection(['d-1', 'd-3'], validDrives, ['d-2'], false)).toEqual(['d-1']);
    expect(reconcileDriveSelection(['d-3'], validDrives, ['d-2'], false)).toEqual(['d-2']);
    expect(reconcileDriveSelection([], validDrives, ['d-1'], false)).toEqual([]);
    expect(reconcileDriveSelection([], validDrives, ['d-1'], true)).toEqual(['d-1']);
  });

  it('evaluates pool stage flags, field errors, and validation toast messages', () => {
    expect(
      hasAnyPoolCleanupStage({
        revokeDrive: false,
        removeOrgMembers: false,
        deleteOrgGroup: false,
        deleteGcpSas: false,
        deleteLocalSas: false,
        deletePool: false,
      })
    ).toBe(false);
    expect(
      hasAnyPoolCleanupStage({
        revokeDrive: false,
        removeOrgMembers: false,
        deleteOrgGroup: false,
        deleteGcpSas: false,
        deleteLocalSas: false,
        deletePool: true,
      })
    ).toBe(true);

    const baseValid = {
      revokeDrive: true,
      driveAdminId: 'acc-drive',
      selectedDriveIds: ['d-1'],
      removeOrgMembers: false,
      deleteOrgGroup: false,
      isFreeGroupEmailInput: false,
      orgGroupAdminId: 'acc-org',
      groupEmail: 'sa@example.com',
      deleteGcpSas: false,
      gcpAccountId: 'acc-gcp',
    };
    expect(buildPoolCleanupFieldErrors(baseValid)).toEqual({
      driveAdminId: undefined,
      selectedDriveIds: undefined,
      orgGroupAdminId: undefined,
      groupEmail: undefined,
      gcpAccountId: undefined,
    });
    expect(getPoolCleanupValidationToast(baseValid)).toBeNull();

    const missingDriveAdmin = { ...baseValid, driveAdminId: '' };
    expect(buildPoolCleanupFieldErrors(missingDriveAdmin).driveAdminId).toBe(
      '共享盘收回：请选择共享盘管理员账号'
    );
    expect(getPoolCleanupValidationToast(missingDriveAdmin)).toBe(
      '共享盘收回：请选择共享盘管理员账号'
    );

    const missingDrives = { ...baseValid, selectedDriveIds: [] };
    expect(buildPoolCleanupFieldErrors(missingDrives).selectedDriveIds).toBe(
      '共享盘收回：请至少勾选 1 个目标共享盘'
    );
    expect(getPoolCleanupValidationToast(missingDrives)).toBe(
      '共享盘收回：请至少勾选 1 个目标共享盘'
    );

    const missingOrgFields = {
      ...baseValid,
      removeOrgMembers: true,
      orgGroupAdminId: '',
      groupEmail: '  ',
    };
    expect(buildPoolCleanupFieldErrors(missingOrgFields).orgGroupAdminId).toBe(
      '请选择域名群组管理员账号'
    );
    expect(buildPoolCleanupFieldErrors(missingOrgFields).groupEmail).toBe('请填写群组邮箱');
    expect(getPoolCleanupValidationToast(missingOrgFields)).toBe(
      '域名群组清理：请选择域名群组管理员账号并填写群组邮箱'
    );

    const missingGcp = { ...baseValid, deleteGcpSas: true, gcpAccountId: '' };
    expect(buildPoolCleanupFieldErrors(missingGcp).gcpAccountId).toBe(
      'GCP 云端 SA 清理：请选择 GCP 建号账号'
    );
    expect(getPoolCleanupValidationToast(missingGcp)).toBe('GCP 云端 SA 清理：请选择 GCP 建号账号');
  });

  it('builds pool and direct cleanup API payloads and pool confirmation message', () => {
    expect(
      buildPoolCleanupRequest({
        dryRun: true,
        poolId: 'pool-1',
        revokeDrive: false,
        driveAdminId: 'acc-drive',
        selectedDriveIds: ['d-1'],
        groupEmail: '  free@googlegroups.com  ',
        isFreeGroupEmailInput: true,
        removeOrgMembers: true,
        deleteOrgGroup: true,
        orgGroupAdminId: 'acc-org',
        deleteGcpSas: false,
        gcpAccountId: 'acc-gcp',
        deleteLocalSas: true,
        deletePool: true,
      })
    ).toEqual({
      dry_run: true,
      pool_id: 'pool-1',
      revoke_drive_permissions: false,
      drive_admin_account_id: '',
      drive_ids: [],
      group_email: 'free@googlegroups.com',
      remove_from_org_group: false,
      delete_org_group: false,
      org_group_account_id: '',
      delete_gcp_sas: false,
      gcp_account_id: '',
      delete_local_sas: true,
      delete_pool: true,
    });

    const sa1 = makeAccount({ id: 'sa-1', auth_type: 'service_account' });
    expect(
      buildDirectCleanupRequest({
        dryRun: false,
        selectedSas: [sa1],
        revokeDrive: true,
        driveAdminId: 'acc-drive',
        selectedDriveIds: ['d-1'],
        groupEmail: ' group@example.com ',
        removeOrgMembers: true,
        orgGroupAdminId: 'acc-org',
        deleteGcpSas: true,
        gcpAccountId: 'acc-gcp',
        deleteLocalSas: true,
      })
    ).toEqual({
      dry_run: false,
      pool_id: '',
      account_ids: ['sa-1'],
      revoke_drive_permissions: true,
      drive_admin_account_id: 'acc-drive',
      drive_ids: ['d-1'],
      group_email: 'group@example.com',
      remove_from_org_group: true,
      delete_org_group: false,
      org_group_account_id: 'acc-org',
      delete_gcp_sas: true,
      gcp_account_id: 'acc-gcp',
      delete_local_sas: true,
      delete_pool: false,
    });

    const msg = buildPoolExecuteConfirmMessage(
      makeReport({
        drive_matched: 2,
        org_group_members_matched: 3,
        org_group_will_delete: true,
        org_group_email: 'sa@example.com',
        gcp_sas_matched: 4,
        local_sas_matched: 5,
        pool_will_delete: true,
      }),
      '主力池'
    );
    expect(msg).toContain('收回共享盘权限 2 条');
    expect(msg).toContain('域名群组移出 SA 3 个');
    expect(msg).toContain('永久删除域名群组 sa@example.com');
    expect(msg).toContain('删除 GCP 云端 SA 4 个');
    expect(msg).toContain('删除本地 SA 记录 5 个');
    expect(msg).toContain('删除号池「主力池」');
  });

  it('matches active jobs for pool and direct modes', () => {
    const provisionOther: ActiveJob = {
      id: 'j-1',
      kind: 'sa_provision',
      target_id: 'p-1',
      target_name: 'Pool',
      action_label: '批量创建',
      phase: 'creating',
      processed: 1,
      total: 2,
      started_at: '2026-01-01T00:00:00Z',
    };
    const provisionCleanup: ActiveJob = {
      ...provisionOther,
      id: 'j-2',
      action_label: '号池清理',
    };
    const directCleanup: ActiveJob = {
      ...provisionOther,
      id: 'j-3',
      kind: 'sa_cleanup',
      action_label: 'SA 联动清理',
    };

    expect(matchCleanupActiveJob([provisionOther, provisionCleanup], true)).toEqual(
      provisionCleanup
    );
    expect(matchCleanupActiveJob([provisionOther], true)).toEqual(provisionOther);
    expect(matchCleanupActiveJob([directCleanup], true)).toBeNull();
    expect(matchCleanupActiveJob([provisionCleanup, directCleanup], false)).toEqual(directCleanup);
    expect(matchCleanupActiveJob([provisionCleanup], false)).toBeUndefined();
  });

  it('populates enabled drive, domain org group, and GCP fields in pool cleanup payloads', () => {
    expect(
      buildPoolCleanupRequest({
        dryRun: false,
        poolId: 'pool-2',
        revokeDrive: true,
        driveAdminId: 'acc-drive',
        selectedDriveIds: ['d-1', 'd-2'],
        groupEmail: '  sa-group@example.com  ',
        isFreeGroupEmailInput: false,
        removeOrgMembers: true,
        deleteOrgGroup: true,
        orgGroupAdminId: 'acc-org',
        deleteGcpSas: true,
        gcpAccountId: 'acc-gcp',
        deleteLocalSas: false,
        deletePool: false,
      })
    ).toEqual({
      dry_run: false,
      pool_id: 'pool-2',
      revoke_drive_permissions: true,
      drive_admin_account_id: 'acc-drive',
      drive_ids: ['d-1', 'd-2'],
      group_email: 'sa-group@example.com',
      remove_from_org_group: true,
      delete_org_group: true,
      org_group_account_id: 'acc-org',
      delete_gcp_sas: true,
      gcp_account_id: 'acc-gcp',
      delete_local_sas: false,
      delete_pool: false,
    });
  });
});
