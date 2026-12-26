import { useCallback, useEffect, useRef, useState } from 'react';
import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { accountsApi } from '../../../api/accounts';
import { isAbortError, isUnauthorizedError } from '../../../api/client';
import { drivesApi } from '../../../api/drives';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { runMutation, type MutationNotify } from '../../../utils/runMutation';
import { useConfirm } from '../../ui/confirmContext';
import type { DiscoveredDrivesData } from '../../accounts/modals/DiscoveredDrivesModal';
import { redactSensitiveErrorText } from '../oauthSessionSecurity';

export interface AccountRowActionHandlers {
  busyAccountId: string;
  onResetHealth: (acc: GoogleAccount) => Promise<void>;
  onScanDrives: (accId: string) => Promise<void>;
  onRemovePersonalDrive: (personalDrive: DriveRecord) => Promise<void>;
  onAddPersonalDrive: (accountId: string) => Promise<void>;
  onEdit: (account: GoogleAccount) => void;
  onDirectCleanup: (target: GoogleAccount) => void;
  onDelete: (acc: GoogleAccount) => Promise<void>;
}

export function useAccountListActions({
  personalDriveAlias,
  onDiscoveredDrives,
}: {
  personalDriveAlias?: string;
  onDiscoveredDrives: (data: DiscoveredDrivesData) => void;
}) {
  const confirmDialog = useConfirm();
  const [busyAccountId, setBusyAccountId] = useState('');
  const mountedRef = useRef(true);
  const scanRequestIdRef = useRef(0);
  const scanAbortControllerRef = useRef<AbortController | null>(null);
  const inFlightActionsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      scanAbortControllerRef.current?.abort();
      scanAbortControllerRef.current = null;
    };
  }, []);

  const safeNotify = useCallback<MutationNotify>((type, msg) => {
    if (!mountedRef.current) return;
    notify(type, type === 'error' ? redactSensitiveErrorText(msg) : msg);
  }, []);

  const runExclusiveAction = useCallback(async (actionKey: string, task: () => Promise<void>) => {
    if (inFlightActionsRef.current.has(actionKey)) return;
    inFlightActionsRef.current.add(actionKey);
    try {
      await task();
    } finally {
      inFlightActionsRef.current.delete(actionKey);
    }
  }, []);

  const handleScanDrives = useCallback(
    async (accId: string) => {
      scanAbortControllerRef.current?.abort();
      const controller = new AbortController();
      scanAbortControllerRef.current = controller;
      const requestId = ++scanRequestIdRef.current;
      setBusyAccountId(accId);
      try {
        const res = await accountsApi.discoverDrives(accId, { signal: controller.signal });
        if (!mountedRef.current || scanRequestIdRef.current !== requestId) {
          return;
        }
        onDiscoveredDrives({
          accountId: accId,
          email: res.email,
          shared_drives: res.shared_drives,
        });
      } catch (e: unknown) {
        if (
          mountedRef.current &&
          scanRequestIdRef.current === requestId &&
          !isAbortError(e) &&
          !isUnauthorizedError(e)
        ) {
          safeNotify('error', getErrorMessage(e));
        }
      } finally {
        if (scanAbortControllerRef.current === controller) {
          scanAbortControllerRef.current = null;
        }
        if (mountedRef.current && scanRequestIdRef.current === requestId) {
          setBusyAccountId('');
        }
      }
    },
    [onDiscoveredDrives, safeNotify]
  );

  const handleResetHealth = useCallback(
    async (acc: GoogleAccount) => {
      await runExclusiveAction(`reset:${acc.id}`, async () => {
        await runMutation(async () => {
          await accountsApi.resetAccountHealth(acc.id);
          if (!mountedRef.current) return;
          safeNotify('info', `已重置「${acc.name}」的调度状态`);
          await refreshAccountsDomain();
        }, safeNotify);
      });
    },
    [runExclusiveAction, safeNotify]
  );

  const handleRemovePersonalDrive = useCallback(
    async (personalDrive: DriveRecord) => {
      const actionKey = `remove-drive:${personalDrive.account_id}:${personalDrive.drive_id}`;
      await runExclusiveAction(actionKey, async () => {
        if (
          !(await confirmDialog({
            title: '移除个人盘',
            message: `确认取消添加个人盘「${personalDrive.drive_name}」？（将从网盘列表移除其本地索引）`,
            confirmLabel: '确认移除',
          })) ||
          !mountedRef.current
        ) {
          return;
        }
        await runMutation(async () => {
          await drivesApi.deleteDrive(personalDrive.drive_id);
          if (!mountedRef.current) return;
          safeNotify('info', '已取消添加个人云端硬盘');
          await refreshAccountsDomain();
        }, safeNotify);
      });
    },
    [confirmDialog, runExclusiveAction, safeNotify]
  );

  const handleAddPersonalDrive = useCallback(
    async (accountId: string) => {
      await runExclusiveAction(`add-drive:${accountId}`, async () => {
        await runMutation(async () => {
          await drivesApi.saveDrive({
            drive_id: 'root',
            account_id: accountId,
            drive_name: personalDriveAlias || '我的云端硬盘',
            is_team_drive: false,
          });
          if (!mountedRef.current) return;
          safeNotify('success', '已添加个人云端硬盘');
          await refreshAccountsDomain();
        }, safeNotify);
      });
    },
    [personalDriveAlias, runExclusiveAction, safeNotify]
  );

  const handleDeleteAccount = useCallback(
    async (acc: GoogleAccount) => {
      await runExclusiveAction(`delete:${acc.id}`, async () => {
        if (
          !(await confirmDialog({
            title: '删除本地账号',
            message: `确认仅删除本地账号「${acc.name}」？（将自动从所属号池移出，不删云端 SA）`,
            confirmLabel: '确认删除',
          })) ||
          !mountedRef.current
        ) {
          return;
        }
        await runMutation(async () => {
          await accountsApi.deleteAccount(acc.id);
          if (!mountedRef.current) return;
          safeNotify('info', '账号已删除并从号池移出');
          await refreshAccountsDomain();
        }, safeNotify);
      });
    },
    [confirmDialog, runExclusiveAction, safeNotify]
  );

  return {
    busyAccountId,
    handleScanDrives,
    handleResetHealth,
    handleRemovePersonalDrive,
    handleAddPersonalDrive,
    handleDeleteAccount,
  };
}
