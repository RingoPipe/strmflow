import { useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { AccountPool } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import {
  formatDeletePoolToast,
  formatProbeRolesToast,
  formatTestPoolToast,
  getPoolAuthModalInitialState,
  type PoolTestReport,
} from './accountPoolHelpers';

interface UsePoolActionsParams {
  expandPool: (poolId: string) => void;
}

export function usePoolActions({ expandPool }: UsePoolActionsParams) {
  const [testingPoolId, setTestingPoolId] = useState('');
  const [auditingPool, setAuditingPool] = useState<AccountPool | null>(null);
  const [probingRolesPoolId, setProbingRolesPoolId] = useState('');
  const [selectedRoleDriveByPool, setSelectedRoleDriveByPool] = useState<Record<string, string>>(
    {}
  );
  const [copyEmailsModal, setCopyEmailsModal] = useState<{
    poolName: string;
    emails: string[];
  } | null>(null);
  const [loadingCopyPoolId, setLoadingCopyPoolId] = useState('');
  const [authModalState, setAuthModalState] = useState<{
    pool: AccountPool;
    initialTab: 'grant' | 'cleanup';
  } | null>(null);
  const [deletingPool, setDeletingPool] = useState<AccountPool | null>(null);
  const [deletePoolIncludeLocalSas, setDeletePoolIncludeLocalSas] = useState(false);
  const [deletingPoolBusy, setDeletingPoolBusy] = useState(false);
  const [testReports, setTestReports] = useState<Record<string, PoolTestReport>>({});

  const { run: runCopyEmails } = useAbortableRequest();
  const { run: runTestPool } = useAbortableRequest();
  const { run: runProbePoolRoles } = useAbortableRequest();
  const copyEmailsReqIdRef = useRef(0);
  const testPoolReqIdRef = useRef(0);
  const probeRolesReqIdRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleOpenAuthModal = (pool: AccountPool, initialTab: 'grant' | 'cleanup' = 'grant') => {
    setAuthModalState(getPoolAuthModalInitialState(pool, initialTab));
  };

  const handleOpenCopyEmails = async (pool: AccountPool) => {
    const reqId = ++copyEmailsReqIdRef.current;
    setLoadingCopyPoolId(pool.id);
    await runCopyEmails((signal) => accountsApi.getPoolSaEmails(pool.id, { signal }), {
      onSuccess: (res) => {
        if (copyEmailsReqIdRef.current !== reqId) return;
        if (res.emails.length === 0) {
          notify('info', `号池「${pool.name}」内没有 Service Account 成员`);
          return;
        }
        setCopyEmailsModal({ poolName: pool.name, emails: res.emails });
      },
      onError: (e) => {
        if (copyEmailsReqIdRef.current !== reqId) return;
        notify('error', getErrorMessage(e));
      },
      onFinally: () => {
        if (copyEmailsReqIdRef.current === reqId) {
          setLoadingCopyPoolId('');
        }
      },
    });
  };

  const handleConfirmDeletePool = async () => {
    if (!deletingPool) return;
    setDeletingPoolBusy(true);
    try {
      const res = await accountsApi.deletePool(deletingPool.id, deletePoolIncludeLocalSas);
      notify(
        'info',
        formatDeletePoolToast(deletingPool.name, deletePoolIncludeLocalSas, res.deleted_sa_count)
      );
      setDeletingPool(null);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '删除号池失败'));
    } finally {
      setDeletingPoolBusy(false);
    }
  };

  const handleTestPool = async (poolId: string) => {
    const reqId = ++testPoolReqIdRef.current;
    setTestingPoolId(poolId);
    try {
      const res = await runTestPool((signal) => accountsApi.testPoolAccounts(poolId, { signal }), {
        onSuccess: (data) => {
          if (testPoolReqIdRef.current !== reqId) return;
          setTestReports((prev) => ({ ...prev, [poolId]: data }));
          expandPool(poolId);
          const toast = formatTestPoolToast(data);
          notify(toast.type, toast.text);
        },
        onError: (e) => {
          if (testPoolReqIdRef.current !== reqId) return;
          notify('error', getErrorMessage(e, '批量测活失败'));
        },
      });
      if (res && mountedRef.current && testPoolReqIdRef.current === reqId) {
        await refreshAccountsDomain();
      }
    } catch (e: unknown) {
      if (mountedRef.current && testPoolReqIdRef.current === reqId) {
        notify('error', getErrorMessage(e, '批量测活失败'));
      }
    } finally {
      if (mountedRef.current && testPoolReqIdRef.current === reqId) {
        setTestingPoolId('');
      }
    }
  };

  const handleResetPoolHealth = async (pool: AccountPool) => {
    try {
      await accountsApi.resetPoolHealth(pool.id);
      notify('info', `已重置「${pool.name}」内全部账号的冷却与异常状态`);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '重置失败'));
    }
  };

  const handleProbePoolRoles = async (pool: AccountPool, targetDriveId = '') => {
    const reqId = ++probeRolesReqIdRef.current;
    setProbingRolesPoolId(pool.id);
    try {
      const res = await runProbePoolRoles(
        (signal) => accountsApi.probePoolRoles(pool.id, targetDriveId, { signal }),
        {
          onSuccess: (data) => {
            if (probeRolesReqIdRef.current !== reqId) return;
            notify('success', formatProbeRolesToast(data));
          },
          onError: (e) => {
            if (probeRolesReqIdRef.current !== reqId) return;
            notify('error', getErrorMessage(e, '检测网盘权限失败'));
          },
        }
      );
      if (res && mountedRef.current && probeRolesReqIdRef.current === reqId) {
        await refreshAccountsDomain();
      }
    } catch (e: unknown) {
      if (mountedRef.current && probeRolesReqIdRef.current === reqId) {
        notify('error', getErrorMessage(e, '检测网盘权限失败'));
      }
    } finally {
      if (mountedRef.current && probeRolesReqIdRef.current === reqId) {
        setProbingRolesPoolId('');
      }
    }
  };

  return {
    testingPoolId,
    auditingPool,
    setAuditingPool,
    probingRolesPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    copyEmailsModal,
    setCopyEmailsModal,
    loadingCopyPoolId,
    deletingPool,
    setDeletingPool,
    deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas,
    deletingPoolBusy,
    handleOpenCopyEmails,
    handleConfirmDeletePool,
    testReports,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
    authModalState,
    setAuthModalState,
    handleOpenAuthModal,
  };
}
