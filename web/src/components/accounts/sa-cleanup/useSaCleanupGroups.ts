import { useEffect, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { notify } from '../../../stores/toastStore';
import type { OrgGroupBrief } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import type { FreeGroupItem } from './types';

interface UseSaCleanupGroupsOptions {
  isPoolMode: boolean;
  driveAdminId: string;
}

export function useSaCleanupGroups({ isPoolMode, driveAdminId }: UseSaCleanupGroupsOptions) {
  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const {
    loading: loadingOrgGroups,
    run: runLoadOrgGroups,
    cancel: cancelLoadOrgGroups,
  } = useAbortableRequest();
  const [freeGroups, setFreeGroups] = useState<FreeGroupItem[]>([]);
  const [freeGroupsError, setFreeGroupsError] = useState<string | null>(null);

  useEffect(() => {
    if (isPoolMode || !driveAdminId) {
      setFreeGroups([]);
      setFreeGroupsError(null);
      return;
    }
    let active = true;
    setFreeGroupsError(null);
    accountsApi
      .listFreeGroups(driveAdminId)
      .then((list) => {
        if (!active) return;
        setFreeGroups(list || []);
      })
      .catch((e: unknown) => {
        if (!active) return;
        const msg = getErrorMessage(e, '加载免费群组列表失败');
        setFreeGroups([]);
        setFreeGroupsError(msg);
        notify('error', msg);
      });
    return () => {
      active = false;
    };
  }, [isPoolMode, driveAdminId]);

  const handleLoadOrgGroups = async (accId: string) => {
    if (!accId) {
      notify('error', '请先选择域名群组管理员账号');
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

  return {
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    cancelLoadOrgGroups,
    freeGroups,
    freeGroupsError,
    handleLoadOrgGroups,
  };
}
