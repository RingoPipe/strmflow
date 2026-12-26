import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { notify } from '../../../stores/toastStore';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import { useConfirm } from '../../ui/confirmContext';
import {
  buildCleanupConfirmMessage,
  buildCleanupSuccessMessage,
  filterAuditItems,
  getDefaultAuditFilterMode,
  pickAutoSelectableDeadAccountIds,
  type AuditCleanupMode,
  type AuditFilterMode,
  type InvalidAccountAuditModalProps,
} from './auditHelpers';

export function useInvalidAccountAudit({
  poolId = '',
  poolName = '',
  onCleaned,
}: Pick<InvalidAccountAuditModalProps, 'poolId' | 'poolName' | 'onCleaned'>) {
  const {
    loading,
    run: runAuditRequest,
    cancel: cancelAudit,
  } = useAbortableRequest({ initialLoading: true });
  const confirmDialog = useConfirm();
  const [audit, setAudit] = useState<AccountAuditResp | null>(null);
  const [filterMode, setFilterMode] = useState<AuditFilterMode>('abnormal');
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [cleanupMode, setCleanupMode] = useState<AuditCleanupMode>(
    poolId ? 'remove_from_pool' : 'delete_accounts'
  );
  const [cleaning, setCleaning] = useState(false);
  const [cleanRes, setCleanRes] = useState<CleanupInvalidAccountsResp | null>(null);

  const mountedRef = useRef(true);
  const currentPoolIdRef = useRef(poolId);
  currentPoolIdRef.current = poolId;
  const cleanupSeqRef = useRef(0);
  const cleanupPendingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const runAudit = useCallback(async () => {
    setCleanRes(null);
    await runAuditRequest((signal) => accountsApi.auditAccounts(poolId, { signal }), {
      onSuccess: (res) => {
        setAudit(res);
        // Pre-select ONLY permanently dead accounts that are NOT primary drive accounts
        setSelectedIds(pickAutoSelectableDeadAccountIds(res));
        setFilterMode(getDefaultAuditFilterMode(res));
      },
      onError: (e) => {
        notify('error', getErrorMessage(e, '账号巡检失败'));
      },
    });
  }, [poolId, runAuditRequest]);

  useEffect(() => {
    cleanupSeqRef.current += 1;
    cleanupPendingRef.current = false;
    setCleaning(false);
    setCleanupMode(poolId ? 'remove_from_pool' : 'delete_accounts');
    setAudit(null);
    setSelectedIds([]);
    setCleanRes(null);
    void runAudit();
    return () => {
      cancelAudit();
    };
  }, [poolId, runAudit, cancelAudit]);

  const filteredItems = useMemo(() => filterAuditItems(audit, filterMode), [audit, filterMode]);
  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const hasDangling = (audit?.dangling_account_ids.length || 0) > 0;
  const canExecute = !loading && !cleaning && (selectedIds.length > 0 || hasDangling);

  const selectAllDead = () => {
    if (!audit) return;
    setSelectedIds(pickAutoSelectableDeadAccountIds(audit));
  };

  const clearSelection = () => {
    setSelectedIds([]);
  };

  const toggleAccountSelection = (accountId: string, checked: boolean) => {
    if (checked) {
      setSelectedIds((prev) => (prev.includes(accountId) ? prev : [...prev, accountId]));
    } else {
      setSelectedIds((prev) => prev.filter((id) => id !== accountId));
    }
  };

  const handleExecuteCleanup = async () => {
    if (!canExecute || cleanupPendingRef.current) return;
    cleanupPendingRef.current = true;
    const cleanupSeq = ++cleanupSeqRef.current;
    const targetPoolId = poolId;
    const targetSelectedIds = selectedIds;
    const targetCleanupMode = cleanupMode;
    try {
      if (
        targetSelectedIds.length > 0 &&
        !(await confirmDialog({
          title: '清理无效账号',
          message: buildCleanupConfirmMessage({
            cleanupMode: targetCleanupMode,
            poolName,
            selectedCount: targetSelectedIds.length,
            danglingCount: audit?.dangling_account_ids.length || 0,
          }),
          confirmLabel: '确认执行',
        }))
      ) {
        return;
      }
      if (
        !mountedRef.current ||
        currentPoolIdRef.current !== targetPoolId ||
        cleanupSeqRef.current !== cleanupSeq
      ) {
        return;
      }
      setCleaning(true);
      try {
        const res = await accountsApi.cleanupInvalidAccounts({
          account_ids: targetSelectedIds,
          pool_id: targetPoolId,
          mode: targetCleanupMode,
          prune_dangling_refs: true,
          allow_bound_drives: false,
        });
        if (
          !mountedRef.current ||
          currentPoolIdRef.current !== targetPoolId ||
          cleanupSeqRef.current !== cleanupSeq
        ) {
          return;
        }
        setCleanRes(res);
        notify('success', buildCleanupSuccessMessage(targetCleanupMode, res));
        await onCleaned();
        if (
          !mountedRef.current ||
          currentPoolIdRef.current !== targetPoolId ||
          cleanupSeqRef.current !== cleanupSeq
        ) {
          return;
        }
        await runAudit();
      } catch (e: unknown) {
        if (
          !mountedRef.current ||
          currentPoolIdRef.current !== targetPoolId ||
          cleanupSeqRef.current !== cleanupSeq
        ) {
          return;
        }
        notify('error', getErrorMessage(e, '清理无效账号失败'));
      } finally {
        if (mountedRef.current && cleanupSeqRef.current === cleanupSeq) {
          setCleaning(false);
        }
      }
    } finally {
      if (cleanupSeqRef.current === cleanupSeq) {
        cleanupPendingRef.current = false;
      }
    }
  };

  return {
    loading,
    audit,
    filterMode,
    setFilterMode,
    selectedIds,
    selectedSet,
    cleanupMode,
    setCleanupMode,
    cleaning,
    cleanRes,
    filteredItems,
    hasDangling,
    canExecute,
    runAudit,
    selectAllDead,
    clearSelection,
    toggleAccountSelection,
    handleExecuteCleanup,
  };
}
