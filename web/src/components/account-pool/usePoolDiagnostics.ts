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
  const [resettingPoolId, setResettingPoolId] = useState('');
  const [selectedRoleDriveByPool, setSelectedRoleDriveByPool] = useState<Record<string, string>>(
    {}
  );
  const [testReports, setTestReports] = useState<Record<string, PoolTestReport>>({});

  const { run: runTestPool } = useAbortableRequest();
  const { run: runProbePoolRoles } = useAbortableRequest();
  const testPoolReqIdRef = useRef(0);
  const probeRolesReqIdRef = useRef(0);
  const testingPoolIdRef = useRef('');
  const probingKeyRef = useRef('');
  const resettingPoolIdsRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    const resettingIds = resettingPoolIdsRef.current;
    return () => {
      mountedRef.current = false;
      testingPoolIdRef.current = '';
      probingKeyRef.current = '';
      resettingIds.clear();
    };
  }, []);

  const handleTestPool = async (poolId: string) => {
    if (testingPoolIdRef.current === poolId) return;
    const reqId = ++testPoolReqIdRef.current;
    testingPoolIdRef.current = poolId;
    setTestingPoolId(poolId);
    try {
      const res = await runTestPool((signal) => accountsApi.testPoolAccounts(poolId, { signal }), {
        onSuccess: (data) => {
          setTestReports((prev) => ({ ...prev, [poolId]: data }));
          expandPool(poolId);
          const toast = formatTestPoolToast(data);
          notify(toast.type, toast.text);
        },
        onError: (e) => {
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
      if (testPoolReqIdRef.current === reqId) {
        testingPoolIdRef.current = '';
        if (mountedRef.current) {
          setTestingPoolId('');
        }
      }
    }
  };

  const handleResetPoolHealth = async (pool: AccountPool) => {
    if (resettingPoolIdsRef.current.has(pool.id)) return;
    resettingPoolIdsRef.current.add(pool.id);
    setResettingPoolId(pool.id);
    try {
      await accountsApi.resetPoolHealth(pool.id);
      if (mountedRef.current) {
        notify('info', `已重置「${pool.name}」内全部账号的冷却与异常状态`);
      }
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e, '重置失败'));
      }
    } finally {
      resettingPoolIdsRef.current.delete(pool.id);
      if (mountedRef.current) {
        setResettingPoolId((curr) => (curr === pool.id ? '' : curr));
      }
    }
  };

  const handleProbePoolRoles = async (pool: AccountPool, targetDriveId = '') => {
    const probeKey = `${pool.id}::${targetDriveId}`;
    if (probingKeyRef.current === probeKey) return;
    const reqId = ++probeRolesReqIdRef.current;
    probingKeyRef.current = probeKey;
    setProbingRolesPoolId(pool.id);
    try {
      const res = await runProbePoolRoles(
        (signal) => accountsApi.probePoolRoles(pool.id, targetDriveId, { signal }),
        {
          onSuccess: (data) => {
            notify('success', formatProbeRolesToast(data));
          },
          onError: (e) => {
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
      if (probeRolesReqIdRef.current === reqId) {
        probingKeyRef.current = '';
        if (mountedRef.current) {
          setProbingRolesPoolId('');
        }
      }
    }
  };

  return {
    testingPoolId,
    probingRolesPoolId,
    resettingPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    testReports,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
  };
}
