import { useEffect, useMemo, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import type { DriveAdminCheckItem, OrgGroupBrief } from '../../../types';
import { getErrorMessage } from '../../../utils/error';
import {
  buildDriveCheckMap,
  buildDriveCheckPayload,
  parseFreeGroupEmail,
  toggleDriveSelection,
  validateDriveCheckAccount,
  validateOrgGroupLoadAccount,
  type ParsedFreeGroupEmail,
} from './saAuthHelpers';
import type { FreeGroupCandidate, SaAuthModeConfiguratorProps } from './types';

export interface SaAuthModeState {
  isWizard: boolean;
  orgGroups: OrgGroupBrief[];
  loadingOrgGroups: boolean;
  clearOrgGroups: () => void;
  handleLoadOrgGroups: (accId: string) => Promise<void>;
  freeGroups: FreeGroupCandidate[];
  loadingFreeGroups: boolean;
  handleLoadFreeGroups: (adminAccId?: string, showToast?: boolean) => Promise<void>;
  driveChecks: DriveAdminCheckItem[];
  checkingDrives: boolean;
  clearDriveChecks: () => void;
  handleCheckDrives: () => Promise<void>;
  driveCheckMap: Map<string, DriveAdminCheckItem>;
  toggleDrive: (driveId: string) => void;
  freeGroupInfo: ParsedFreeGroupEmail;
  scanAdminId: string;
}

export function useSaAuthModeState({
  variant,
  authMode,
  groupEmail,
  driveAdminAccountId,
  selectedDriveIds,
  onSelectedDriveIdsChange,
  fallbackFreeGroupScanAccountId = '',
  checkPoolId,
  notify,
}: Pick<
  SaAuthModeConfiguratorProps,
  | 'variant'
  | 'authMode'
  | 'groupEmail'
  | 'driveAdminAccountId'
  | 'selectedDriveIds'
  | 'onSelectedDriveIdsChange'
  | 'fallbackFreeGroupScanAccountId'
  | 'checkPoolId'
  | 'notify'
>): SaAuthModeState {
  const isWizard = variant === 'wizard';

  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const [loadingOrgGroups, setLoadingOrgGroups] = useState(false);
  const [freeGroups, setFreeGroups] = useState<FreeGroupCandidate[]>([]);
  const [loadingFreeGroups, setLoadingFreeGroups] = useState(false);
  const [driveChecks, setDriveChecks] = useState<DriveAdminCheckItem[]>([]);
  const [checkingDrives, setCheckingDrives] = useState(false);

  const handleLoadOrgGroups = async (accId: string) => {
    const validationErr = validateOrgGroupLoadAccount(accId);
    if (validationErr) {
      notify('error', validationErr);
      return;
    }
    setLoadingOrgGroups(true);
    try {
      const list = await accountsApi.listOrgGroups(accId);
      setOrgGroups(list);
      if (list.length === 0) {
        notify('info', '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）');
      } else {
        notify('success', `已读取 ${list.length} 个域名群组`);
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '读取域名群组失败'));
    } finally {
      setLoadingOrgGroups(false);
    }
  };

  const handleLoadFreeGroups = async (adminAccId = '', showToast = false) => {
    setLoadingFreeGroups(true);
    try {
      const list = await accountsApi.listFreeGroups(adminAccId);
      setFreeGroups(list);
      if (showToast) {
        notify(
          list.length > 0 ? 'success' : 'info',
          list.length > 0
            ? `已读取 ${list.length} 个已有免费群组（来自共享盘权限反查/本地历史）`
            : '暂未在已录入共享盘权限或本地历史中发现 @googlegroups.com 群组，可点击「查看我的免费群」直接查询'
        );
      }
    } catch (e: unknown) {
      if (showToast) notify('error', getErrorMessage(e, '反查免费群组失败'));
    } finally {
      setLoadingFreeGroups(false);
    }
  };

  useEffect(() => {
    if (isWizard && authMode === 'free_group') {
      void handleLoadFreeGroups(driveAdminAccountId, false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isWizard, authMode, driveAdminAccountId]);

  const handleCheckDrives = async () => {
    const validationErr = validateDriveCheckAccount(driveAdminAccountId);
    if (validationErr) {
      notify('error', validationErr);
      return;
    }
    setCheckingDrives(true);
    try {
      const items = await accountsApi.checkSaProvisionDrives(
        buildDriveCheckPayload({
          driveAdminAccountId,
          selectedDriveIds,
          checkPoolId,
        })
      );
      setDriveChecks(items);
      notify('success', `已完成 ${items.length} 个共享盘的管理权限与 600 成员水位预检`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setCheckingDrives(false);
    }
  };

  const toggleDrive = (driveId: string) => {
    onSelectedDriveIdsChange(toggleDriveSelection(selectedDriveIds, driveId));
  };

  const driveCheckMap = useMemo(() => buildDriveCheckMap(driveChecks), [driveChecks]);
  const freeGroupInfo = useMemo(() => parseFreeGroupEmail(groupEmail), [groupEmail]);
  const scanAdminId = driveAdminAccountId || fallbackFreeGroupScanAccountId;

  return {
    isWizard,
    orgGroups,
    loadingOrgGroups,
    clearOrgGroups: () => setOrgGroups([]),
    handleLoadOrgGroups,
    freeGroups,
    loadingFreeGroups,
    handleLoadFreeGroups,
    driveChecks,
    checkingDrives,
    clearDriveChecks: () => setDriveChecks([]),
    handleCheckDrives,
    driveCheckMap,
    toggleDrive,
    freeGroupInfo,
    scanAdminId,
  };
}
