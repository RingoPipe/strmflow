import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import type { DriveAdminCheckItem } from '../../../types';
import { useSaAuthModeState } from './useSaAuthModeState';

function makeDriveCheck(overrides: Partial<DriveAdminCheckItem> = {}): DriveAdminCheckItem {
  return {
    drive_id: 'drv-1',
    drive_name: 'Movies HD',
    can_manage_members: true,
    domain_users_only: false,
    total_members: 120,
    group_members: 2,
    direct_sa_members: 10,
    remaining_slots: 480,
    already_present_count: 0,
    error: '',
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useSaAuthModeState', () => {
  it('loads org groups, handles empty/non-empty/error responses, and clears org groups', async () => {
    const notify = vi.fn();
    const listOrgSpy = vi
      .spyOn(accountsApi, 'listOrgGroups')
      .mockResolvedValueOnce([{ email: 'sa@example.com', name: 'SA', direct_members_count: 5 }])
      .mockResolvedValueOnce([])
      .mockRejectedValueOnce(new Error('403 forbidden'));

    const { result } = renderHook(() =>
      useSaAuthModeState({
        variant: 'pool_modal',
        authMode: 'org_group',
        groupEmail: '',
        driveAdminAccountId: '',
        selectedDriveIds: [],
        onSelectedDriveIdsChange: vi.fn(),
        notify,
      })
    );

    expect(result.current.isWizard).toBe(false);

    // Empty account validation
    await act(async () => {
      await result.current.handleLoadOrgGroups('');
    });
    expect(listOrgSpy).not.toHaveBeenCalled();
    expect(notify).toHaveBeenCalledWith('error', '请先选择域名群组管理员账号');

    // Non-empty result
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.orgGroups).toHaveLength(1);
    expect(notify).toHaveBeenLastCalledWith('success', '已读取 1 个域名群组');

    // Clear org groups
    act(() => {
      result.current.clearOrgGroups();
    });
    expect(result.current.orgGroups).toEqual([]);

    // Empty list result
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(notify).toHaveBeenLastCalledWith(
      'info',
      '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）'
    );

    // API rejection
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(notify).toHaveBeenLastCalledWith('error', '403 forbidden');
    expect(result.current.loadingOrgGroups).toBe(false);
  });

  it('auto-loads free groups only in wizard free_group mode and emits toasts only when showToast is true', async () => {
    const notify = vi.fn();
    const listFreeSpy = vi
      .spyOn(accountsApi, 'listFreeGroups')
      .mockResolvedValueOnce([
        {
          email: 'media@googlegroups.com',
          drive_names: ['Movies'],
          source: 'drive_scan',
          manage_url: 'https://groups.google.com/g/media/members',
        },
      ])
      .mockResolvedValueOnce([])
      .mockRejectedValueOnce(new Error('scan failed'));

    const { result } = renderHook(() =>
      useSaAuthModeState({
        variant: 'wizard',
        authMode: 'free_group',
        groupEmail: 'media@googlegroups.com',
        driveAdminAccountId: '',
        selectedDriveIds: ['drv-1'],
        onSelectedDriveIdsChange: vi.fn(),
        fallbackFreeGroupScanAccountId: 'acc-fallback',
        notify,
      })
    );

    expect(result.current.isWizard).toBe(true);
    expect(result.current.scanAdminId).toBe('acc-fallback');
    expect(result.current.freeGroupInfo.isFreeGroupEmail).toBe(true);

    await waitFor(() => {
      expect(listFreeSpy).toHaveBeenCalledWith('');
      expect(result.current.freeGroups).toHaveLength(1);
    });
    // Auto-load has showToast=false
    expect(notify).not.toHaveBeenCalled();

    // Manual scan with empty result emits info toast
    await act(async () => {
      await result.current.handleLoadFreeGroups('acc-fallback', true);
    });
    expect(notify).toHaveBeenCalledWith(
      'info',
      expect.stringContaining('暂未在已录入共享盘权限或本地历史中发现')
    );

    // Manual scan error emits error toast
    await act(async () => {
      await result.current.handleLoadFreeGroups('acc-fallback', true);
    });
    expect(notify).toHaveBeenLastCalledWith('error', 'scan failed');
    expect(result.current.loadingFreeGroups).toBe(false);
  });

  it('checks drives, maps results by drive_id, clears checks, and toggles drive selection', async () => {
    const notify = vi.fn();
    const onSelectedDriveIdsChange = vi.fn();
    const checkSpy = vi
      .spyOn(accountsApi, 'checkSaProvisionDrives')
      .mockResolvedValueOnce([makeDriveCheck({ drive_id: 'drv-1', total_members: 200 })])
      .mockRejectedValueOnce(new Error('drive check error'));

    const { result, rerender } = renderHook(
      ({ driveAdminAccountId }: { driveAdminAccountId: string }) =>
        useSaAuthModeState({
          variant: 'wizard',
          authMode: 'direct_sa',
          groupEmail: '',
          driveAdminAccountId,
          selectedDriveIds: ['drv-1'],
          onSelectedDriveIdsChange,
          checkPoolId: 'pool-9',
          notify,
        }),
      { initialProps: { driveAdminAccountId: '' } }
    );

    // Missing drive admin validation
    await act(async () => {
      await result.current.handleCheckDrives();
    });
    expect(checkSpy).not.toHaveBeenCalled();
    expect(notify).toHaveBeenCalledWith('error', '请先选择共享盘管理员 OAuth 账号后再执行水位预检');

    // Toggle drive delegates to onSelectedDriveIdsChange
    act(() => {
      result.current.toggleDrive('drv-2');
    });
    expect(onSelectedDriveIdsChange).toHaveBeenCalledWith(['drv-1', 'drv-2']);

    // With drive admin set, executes check and populates driveCheckMap
    rerender({ driveAdminAccountId: 'acc-drive' });
    await act(async () => {
      await result.current.handleCheckDrives();
    });

    expect(checkSpy).toHaveBeenCalledWith({
      drive_admin_account_id: 'acc-drive',
      drive_ids: ['drv-1'],
      pool_id: 'pool-9',
    });
    expect(result.current.driveCheckMap.get('drv-1')?.total_members).toBe(200);
    expect(notify).toHaveBeenLastCalledWith(
      'success',
      '已完成 1 个共享盘的管理权限与 600 成员水位预检'
    );

    act(() => {
      result.current.clearDriveChecks();
    });
    expect(result.current.driveCheckMap.size).toBe(0);

    // Error handling
    await act(async () => {
      await result.current.handleCheckDrives();
    });
    expect(notify).toHaveBeenLastCalledWith('error', 'drive check error');
    expect(result.current.checkingDrives).toBe(false);
  });
});
