import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { getToasts } from '../../../stores/toastStore';
import type { DriveAdminCheckItem, OrgGroupBrief } from '../../../types/accounts';
import { useSaAuthModeState } from './useSaAuthModeState';
import type { FreeGroupCandidate, SaAuthFormValue } from './types';

function makeFormValue(overrides: Partial<SaAuthFormValue> = {}): SaAuthFormValue {
  return {
    authMode: 'org_group',
    orgGroupAccountId: '',
    groupEmail: '',
    driveAdminAccountId: '',
    driveRole: 'reader',
    selectedDriveIds: [],
    ...overrides,
  };
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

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
    const listOrgSpy = vi
      .spyOn(accountsApi, 'listOrgGroups')
      .mockResolvedValueOnce([{ email: 'sa@example.com', name: 'SA', direct_members_count: 5 }])
      .mockResolvedValueOnce([])
      .mockRejectedValueOnce(new Error('403 forbidden'));

    const { result } = renderHook(() =>
      useSaAuthModeState({
        variant: 'pool_modal',
        value: makeFormValue({ authMode: 'org_group' }),
        onChange: vi.fn(),
      })
    );

    expect(result.current.isWizard).toBe(false);

    // Empty account validation
    await act(async () => {
      await result.current.handleLoadOrgGroups('');
    });
    expect(listOrgSpy).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请先选择域名群组管理员账号' })
    );

    // Non-empty result
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(result.current.orgGroups).toHaveLength(1);
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'success',
      text: '已读取 1 个域名群组',
    });

    // Clear org groups
    act(() => {
      result.current.clearOrgGroups();
    });
    expect(result.current.orgGroups).toEqual([]);

    // Empty list result
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'info',
      text: '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）',
    });

    // API rejection
    await act(async () => {
      await result.current.handleLoadOrgGroups('acc-org');
    });
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'error',
      text: '403 forbidden',
    });
    expect(result.current.loadingOrgGroups).toBe(false);
  });

  it('auto-loads free groups only in wizard free_group mode and emits toasts only when showToast is true', async () => {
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
        value: makeFormValue({
          authMode: 'free_group',
          groupEmail: 'media@googlegroups.com',
          selectedDriveIds: ['drv-1'],
        }),
        onChange: vi.fn(),
        fallbackFreeGroupScanAccountId: 'acc-fallback',
      })
    );

    expect(result.current.isWizard).toBe(true);
    expect(result.current.scanAdminId).toBe('acc-fallback');
    expect(result.current.freeGroupInfo.isFreeGroupEmail).toBe(true);

    await waitFor(() => {
      expect(listFreeSpy).toHaveBeenCalledWith('', { signal: expect.any(AbortSignal) });
      expect(result.current.freeGroups).toHaveLength(1);
    });
    // Auto-load has showToast=false
    expect(getToasts()).toHaveLength(0);

    // Manual scan with empty result emits info toast
    await act(async () => {
      await result.current.handleLoadFreeGroups('acc-fallback', true);
    });
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'info',
      text: expect.stringContaining('暂未在已录入共享盘权限或本地历史中发现'),
    });

    // Manual scan error emits error toast
    await act(async () => {
      await result.current.handleLoadFreeGroups('acc-fallback', true);
    });
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'error',
      text: 'scan failed',
    });
    expect(result.current.loadingFreeGroups).toBe(false);
  });

  it('checks drives, maps results by drive_id, clears checks, and toggles drive selection', async () => {
    const onChange = vi.fn();
    const checkSpy = vi
      .spyOn(accountsApi, 'checkSaProvisionDrives')
      .mockResolvedValueOnce([makeDriveCheck({ drive_id: 'drv-1', total_members: 200 })])
      .mockRejectedValueOnce(new Error('drive check error'));

    const { result, rerender } = renderHook(
      ({ driveAdminAccountId }: { driveAdminAccountId: string }) =>
        useSaAuthModeState({
          variant: 'wizard',
          value: makeFormValue({
            authMode: 'direct_sa',
            driveAdminAccountId,
            selectedDriveIds: ['drv-1'],
          }),
          onChange,
          checkPoolId: 'pool-9',
        }),
      { initialProps: { driveAdminAccountId: '' } }
    );

    // Missing drive admin validation
    await act(async () => {
      await result.current.handleCheckDrives();
    });
    expect(checkSpy).not.toHaveBeenCalled();
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'error',
      text: '请先选择共享盘管理员 OAuth 账号后再执行水位预检',
    });

    // Toggle drive delegates to onChange
    act(() => {
      result.current.toggleDrive('drv-2');
    });
    expect(onChange).toHaveBeenCalledWith({ selectedDriveIds: ['drv-1', 'drv-2'] });

    // With drive admin set, executes check and populates driveCheckMap
    rerender({ driveAdminAccountId: 'acc-drive' });
    await act(async () => {
      await result.current.handleCheckDrives();
    });

    expect(checkSpy).toHaveBeenCalledWith(
      {
        drive_admin_account_id: 'acc-drive',
        drive_ids: ['drv-1'],
        pool_id: 'pool-9',
      },
      { signal: expect.any(AbortSignal) }
    );
    expect(result.current.driveCheckMap.get('drv-1')?.total_members).toBe(200);
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'success',
      text: '已完成 1 个共享盘的管理权限与 600 成员水位预检',
    });

    act(() => {
      result.current.clearDriveChecks();
    });
    expect(result.current.driveCheckMap.size).toBe(0);

    // Error handling
    await act(async () => {
      await result.current.handleCheckDrives();
    });
    expect(getToasts()[getToasts().length - 1]).toMatchObject({
      type: 'error',
      text: 'drive check error',
    });
    expect(result.current.checkingDrives).toBe(false);
  });

  it('aborts in-flight org group requests on clearOrgGroups or out-of-order account switches', async () => {
    const first = createDeferred<OrgGroupBrief[]>();
    const second = createDeferred<OrgGroupBrief[]>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'listOrgGroups').mockImplementation((_accId, opts) => {
      signals.push(opts?.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });

    const { result } = renderHook(() =>
      useSaAuthModeState({
        variant: 'pool_modal',
        value: makeFormValue({ authMode: 'org_group' }),
        onChange: vi.fn(),
      })
    );

    let req1!: Promise<void>;
    act(() => {
      req1 = result.current.handleLoadOrgGroups('acc-a');
    });
    expect(result.current.loadingOrgGroups).toBe(true);
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      result.current.clearOrgGroups();
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(result.current.loadingOrgGroups).toBe(false);

    let req2!: Promise<void>;
    act(() => {
      req2 = result.current.handleLoadOrgGroups('acc-b');
    });
    expect(result.current.loadingOrgGroups).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    await act(async () => {
      second.resolve([{ email: 'new@example.com', name: 'New', direct_members_count: 2 }]);
      await req2;
    });
    expect(result.current.orgGroups).toEqual([
      { email: 'new@example.com', name: 'New', direct_members_count: 2 },
    ]);

    await act(async () => {
      first.resolve([{ email: 'stale@example.com', name: 'Stale', direct_members_count: 9 }]);
      await req1;
    });

    expect(result.current.orgGroups).toEqual([
      { email: 'new@example.com', name: 'New', direct_members_count: 2 },
    ]);
    expect(getToasts()).toHaveLength(1);
    expect(getToasts()[0]).toMatchObject({ type: 'success', text: '已读取 1 个域名群组' });
  });

  it('aborts in-flight free-group scans on admin/mode change and unmount', async () => {
    const first = createDeferred<FreeGroupCandidate[]>();
    const second = createDeferred<FreeGroupCandidate[]>();
    const third = createDeferred<FreeGroupCandidate[]>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'listFreeGroups').mockImplementation((_adminId, opts) => {
      signals.push(opts?.signal);
      if (signals.length === 1) return first.promise;
      if (signals.length === 2) return second.promise;
      return third.promise;
    });

    const { result, rerender, unmount } = renderHook(
      ({
        authMode,
        driveAdminAccountId,
      }: {
        authMode: 'free_group' | 'org_group';
        driveAdminAccountId: string;
      }) =>
        useSaAuthModeState({
          variant: 'wizard',
          value: makeFormValue({ authMode, driveAdminAccountId }),
          onChange: vi.fn(),
        }),
      {
        initialProps: {
          authMode: 'free_group' as 'free_group' | 'org_group',
          driveAdminAccountId: 'acc-1',
        },
      }
    );

    await waitFor(() => {
      expect(signals).toHaveLength(1);
    });
    expect(signals[0]?.aborted).toBe(false);

    rerender({ authMode: 'free_group', driveAdminAccountId: 'acc-2' });
    await waitFor(() => {
      expect(signals).toHaveLength(2);
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    await act(async () => {
      second.resolve([
        {
          email: 'fresh@googlegroups.com',
          drive_names: ['Movies'],
          source: 'drive_scan',
          manage_url: 'https://groups.google.com/g/fresh/members',
        },
      ]);
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(result.current.freeGroups.map((g) => g.email)).toEqual(['fresh@googlegroups.com']);
    });

    await act(async () => {
      first.resolve([
        {
          email: 'stale@googlegroups.com',
          drive_names: ['Old'],
          source: 'drive_scan',
          manage_url: 'https://groups.google.com/g/stale/members',
        },
      ]);
      await Promise.resolve();
    });
    expect(result.current.freeGroups.map((g) => g.email)).toEqual(['fresh@googlegroups.com']);

    let manualReq!: Promise<void>;
    act(() => {
      manualReq = result.current.handleLoadFreeGroups('acc-2', true);
    });
    expect(signals).toHaveLength(3);
    expect(signals[2]?.aborted).toBe(false);

    rerender({ authMode: 'org_group', driveAdminAccountId: 'acc-2' });
    expect(signals[2]?.aborted).toBe(true);

    unmount();
    await act(async () => {
      third.reject(new Error('late scan failure'));
      await manualReq;
    });
    expect(getToasts()).toHaveLength(0);
  });

  it('aborts in-flight drive checks on clearDriveChecks and unmount', async () => {
    const first = createDeferred<DriveAdminCheckItem[]>();
    const second = createDeferred<DriveAdminCheckItem[]>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'checkSaProvisionDrives').mockImplementation((_payload, opts) => {
      signals.push(opts?.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });

    const { result, unmount } = renderHook(() =>
      useSaAuthModeState({
        variant: 'wizard',
        value: makeFormValue({
          authMode: 'direct_sa',
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
        }),
        onChange: vi.fn(),
      })
    );

    let req1!: Promise<void>;
    act(() => {
      req1 = result.current.handleCheckDrives();
    });
    expect(result.current.checkingDrives).toBe(true);
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      result.current.clearDriveChecks();
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(result.current.checkingDrives).toBe(false);

    await act(async () => {
      first.resolve([makeDriveCheck({ drive_id: 'drv-1', total_members: 500 })]);
      await req1;
    });
    expect(result.current.driveChecks).toEqual([]);
    expect(getToasts()).toHaveLength(0);

    let req2!: Promise<void>;
    act(() => {
      req2 = result.current.handleCheckDrives();
    });
    expect(signals[1]?.aborted).toBe(false);

    unmount();
    expect(signals[1]?.aborted).toBe(true);
    await act(async () => {
      second.reject(new Error('late drive check error'));
      await req2;
    });
    expect(getToasts()).toHaveLength(0);
  });
});
