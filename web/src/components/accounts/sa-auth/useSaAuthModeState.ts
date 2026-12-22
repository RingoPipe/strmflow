import { useCallback, useEffect, useMemo, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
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
  const {
    loading: loadingOrgGroups,
    run: runLoadOrgGroups,
    cancel: cancelLoadOrgGroups,
  } = useAbortableRequest();
  const [freeGroups, setFreeGroups] = useState<FreeGroupCandidate[]>([]);
  const {
    loading: loadingFreeGroups,
    run: runLoadFreeGroups,
    cancel: cancelLoadFreeGroups,
  } = useAbortableRequest();
  const [driveChecks, setDriveChecks] = useState<DriveAdminCheckItem[]>([]);
  const {
    loading: checkingDrives,
    run: runCheckDrives,
    cancel: cancelCheckDrives,
  } = useAbortableRequest();

  const clearOrgGroups = useCallback(() => {
    cancelLoadOrgGroups();
    setOrgGroups([]);
  }, [cancelLoadOrgGroups]);

  const clearDriveChecks = useCallback(() => {
    cancelCheckDrives();
    setDriveChecks([]);
  }, [cancelCheckDrives]);

  const handleLoadOrgGroups = async (accId: string) => {
    const validationErr = validateOrgGroupLoadAccount(accId);
    if (validationErr) {
      notify('error', validationErr);
      return;
    }
    await runLoadOrgGroups((signal) => accountsApi.listOrgGroups(accId, { signal }), {
      onSuccess: (list) => {
        setOrgGroups(list);
        if (list.length === 0) {
          notify('info', '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）');
        } else {
          notify('success', `已读取 ${list.length} 个域名群组`);
        }
      },
      onError: (e) => {
        notify('error', getErrorMessage(e, '读取域名群组失败'));
      },
    });
  };

  const handleLoadFreeGroups = async (adminAccId = '', showToast = false) => {
    await runLoadFreeGroups((signal) => accountsApi.listFreeGroups(adminAccId, { signal }), {
      onSuccess: (list) => {
        setFreeGroups(list);
        if (showToast) {
          notify(
            list.length > 0 ? 'success' : 'info',
            list.length > 0
              ? `已读取 ${list.length} 个已有免费群组（来自共享盘权限反查/本地历史）`
              : '暂未在已录入共享盘权限或本地历史中发现 @googlegroups.com 群组，可点击「查看我的免费群」直接查询'
          );
        }
      },
      onError: (e) => {
        if (showToast) notify('error', getErrorMessage(e, '反查免费群组失败'));
      },
    });
  };

  useEffect(() => {
    if (isWizard && authMode === 'free_group') {
      void handleLoadFreeGroups(driveAdminAccountId, false);
      return () => {
        cancelLoadFreeGroups();
      };
    }
    cancelLoadFreeGroups();
    return undefined;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isWizard, authMode, driveAdminAccountId, cancelLoadFreeGroups]);

  const handleCheckDrives = async () => {
    const validationErr = validateDriveCheckAccount(driveAdminAccountId);
    if (validationErr) {
      notify('error', validationErr);
      return;
    }
    const payload = buildDriveCheckPayload({
      driveAdminAccountId,
      selectedDriveIds,
      checkPoolId,
    });
    await runCheckDrives((signal) => accountsApi.checkSaProvisionDrives(payload, { signal }), {
      onSuccess: (items) => {
        setDriveChecks(items);
        notify('success', `已完成 ${items.length} 个共享盘的管理权限与 600 成员水位预检`);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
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
    clearOrgGroups,
    handleLoadOrgGroups,
    freeGroups,
    loadingFreeGroups,
    handleLoadFreeGroups,
    driveChecks,
    checkingDrives,
    clearDriveChecks,
    handleCheckDrives,
    driveCheckMap,
    toggleDrive,
    freeGroupInfo,
    scanAdminId,
  };
}
