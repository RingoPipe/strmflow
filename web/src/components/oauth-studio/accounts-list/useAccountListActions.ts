import { useCallback, useState } from 'react';
import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { accountsApi } from '../../../api/accounts';
import { drivesApi } from '../../../api/drives';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { runMutation } from '../../../utils/runMutation';
import { useConfirm } from '../../ui/confirmContext';
import type { DiscoveredDrivesData } from '../../accounts/modals/DiscoveredDrivesModal';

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

  const handleScanDrives = useCallback(
    async (accId: string) => {
      setBusyAccountId(accId);
      try {
        const res = await accountsApi.discoverDrives(accId);
        onDiscoveredDrives({
          accountId: accId,
          email: res.email,
          shared_drives: res.shared_drives,
        });
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      } finally {
        setBusyAccountId('');
      }
    },
    [onDiscoveredDrives]
  );

  const handleResetHealth = useCallback(async (acc: GoogleAccount) => {
    await runMutation(async () => {
      await accountsApi.resetAccountHealth(acc.id);
      notify('info', `已重置「${acc.name}」的调度状态`);
      await refreshAccountsDomain();
    }, notify);
  }, []);

  const handleRemovePersonalDrive = useCallback(
    async (personalDrive: DriveRecord) => {
      if (
        !(await confirmDialog({
          title: '移除个人盘',
          message: `确认取消添加个人盘「${personalDrive.drive_name}」？（将从网盘列表移除其本地索引）`,
          confirmLabel: '确认移除',
        }))
      ) {
        return;
      }
      try {
        await drivesApi.deleteDrive(personalDrive.drive_id);
        notify('info', '已取消添加个人云端硬盘');
        await refreshAccountsDomain();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [confirmDialog]
  );

  const handleAddPersonalDrive = useCallback(
    async (accountId: string) => {
      try {
        await drivesApi.saveDrive({
          drive_id: 'root',
          account_id: accountId,
          drive_name: personalDriveAlias || '我的云端硬盘',
          is_team_drive: false,
        });
        notify('success', '已添加个人云端硬盘');
        await refreshAccountsDomain();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [personalDriveAlias]
  );

  const handleDeleteAccount = useCallback(
    async (acc: GoogleAccount) => {
      if (
        !(await confirmDialog({
          title: '删除本地账号',
          message: `确认仅删除本地账号「${acc.name}」？（将自动从所属号池移出，不删云端 SA）`,
          confirmLabel: '确认删除',
        }))
      ) {
        return;
      }
      await runMutation(async () => {
        await accountsApi.deleteAccount(acc.id);
        notify('info', '账号已删除并从号池移出');
        await refreshAccountsDomain();
      }, notify);
    },
    [confirmDialog]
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
