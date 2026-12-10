import { useEffect, useMemo, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types';
import { getErrorMessage } from '../../../utils/error';
import { useConfirm } from '../../UiPrimitives';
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
  notify,
}: Pick<InvalidAccountAuditModalProps, 'poolId' | 'poolName' | 'onCleaned' | 'notify'>) {
  const [loading, setLoading] = useState(true);
  const confirmDialog = useConfirm();
  const [audit, setAudit] = useState<AccountAuditResp | null>(null);
  const [filterMode, setFilterMode] = useState<AuditFilterMode>('abnormal');
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [cleanupMode, setCleanupMode] = useState<AuditCleanupMode>(
    poolId ? 'remove_from_pool' : 'delete_accounts'
  );
  const [cleaning, setCleaning] = useState(false);
  const [cleanRes, setCleanRes] = useState<CleanupInvalidAccountsResp | null>(null);

  const runAudit = async () => {
    setLoading(true);
    setCleanRes(null);
    try {
      const res = await accountsApi.auditAccounts(poolId);
      setAudit(res);
      // Pre-select ONLY permanently dead accounts that are NOT primary drive accounts
      setSelectedIds(pickAutoSelectableDeadAccountIds(res));
      setFilterMode(getDefaultAuditFilterMode(res));
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '账号巡检失败'));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void runAudit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [poolId]);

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
    if (!canExecute) return;
    if (
      selectedIds.length > 0 &&
      !(await confirmDialog({
        title: '清理无效账号',
        message: buildCleanupConfirmMessage({
          cleanupMode,
          poolName,
          selectedCount: selectedIds.length,
          danglingCount: audit?.dangling_account_ids.length || 0,
        }),
        confirmLabel: '确认执行',
      }))
    ) {
      return;
    }
    setCleaning(true);
    try {
      const res = await accountsApi.cleanupInvalidAccounts({
        account_ids: selectedIds,
        pool_id: poolId,
        mode: cleanupMode,
        prune_dangling_refs: true,
        allow_bound_drives: false,
      });
      setCleanRes(res);
      notify('success', buildCleanupSuccessMessage(cleanupMode, res));
      await onCleaned();
      await runAudit();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清理无效账号失败'));
    } finally {
      setCleaning(false);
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
