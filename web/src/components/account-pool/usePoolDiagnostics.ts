import { useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { AccountPool } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import {
  formatProbeRolesToast,
  formatTestPoolToast,
  type PoolTestReport,
} from './accountPoolHelpers';

interface UsePoolDiagnosticsParams {
  expandPool: (poolId: string) => void;
}

export function usePoolDiagnostics({ expandPool }: UsePoolDiagnosticsParams) {
  const [testingPoolId, setTestingPoolId] = useState('');
  const [probingRolesPoolId, setProbingRolesPoolId] = useState('');
  const [selectedRoleDriveByPool, setSelectedRoleDriveByPool] = useState<Record<string, string>>(
    {}
  );
  const [testReports, setTestReports] = useState<Record<string, PoolTestReport>>({});

  const { run: runTestPool } = useAbortableRequest();
  const { run: runProbePoolRoles } = useAbortableRequest();
  const testPoolReqIdRef = useRef(0);
  const probeRolesReqIdRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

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
    probingRolesPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    testReports,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
  };
}
