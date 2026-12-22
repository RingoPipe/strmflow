import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import { accountsApi } from '../../api/accounts';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { EditingPoolDraft } from '../accounts/modals/PoolEditorModal';
import { getErrorMessage } from '../../utils/error';

export interface UseAccountPoolsParams {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  healthList: AccountHealthSnapshot[];
  driveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
}

export function useAccountPools({
  accounts,
  pools,
  healthList,
  driveRoles = [],
  drives = [],
}: UseAccountPoolsParams) {
  const healthMap = useMemo(() => {
    const m = new Map<string, AccountHealthSnapshot>();
    healthList.forEach((h) => m.set(h.account_id, h));
    return m;
  }, [healthList]);

  const roleMap = useMemo(() => {
    const m = new Map<string, AccountDriveRole>();
    driveRoles.forEach((r) => m.set(`${r.account_id}::${r.drive_id}`, r));
    return m;
  }, [driveRoles]);

  const accountMap = useMemo(() => {
    const m = new Map<string, GoogleAccount>();
    accounts.forEach((a) => m.set(a.id, a));
    return m;
  }, [accounts]);

  const [editingPool, setEditingPoolState] = useState<EditingPoolDraft | null>(null);
  const [editingPoolBaselineKey, setEditingPoolBaselineKey] = useState<string | null>(null);
  const [poolFieldErrors, setPoolFieldErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const editingPoolRef = useRef<EditingPoolDraft | null>(editingPool);
  editingPoolRef.current = editingPool;
  const savingRef = useRef(false);

  const setEditingPool = useCallback((next: EditingPoolDraft | null) => {
    if (!next) {
      if (savingRef.current) return;
      editingPoolRef.current = null;
      setEditingPoolState(null);
      setEditingPoolBaselineKey(null);
      setPoolFieldErrors({});
      return;
    }
    const prev = editingPoolRef.current;
    editingPoolRef.current = next;
    if (!prev || prev.id !== next.id) {
      setEditingPoolBaselineKey(serializeNormalized(next));
      setPoolFieldErrors({});
    } else if (prev.name !== next.name) {
      setPoolFieldErrors((curr) => {
        if (!curr.name) return curr;
        const rest = { ...curr };
        delete rest.name;
        return rest;
      });
    }
    setEditingPoolState(next);
  }, []);

  const isEditingPoolDirty = useMemo(() => {
    if (!editingPool || editingPoolBaselineKey === null) return false;
    return serializeNormalized(editingPool) !== editingPoolBaselineKey;
  }, [editingPool, editingPoolBaselineKey]);
  const [testingPoolId, setTestingPoolId] = useState('');
  const [auditingPool, setAuditingPool] = useState<AccountPool | null>(null);
  const [probingRolesPoolId, setProbingRolesPoolId] = useState('');
  const [selectedRoleDriveByPool, setSelectedRoleDriveByPool] = useState<Record<string, string>>(
    {}
  );
  const [collapsedPools, setCollapsedPools] = useState<Record<string, boolean>>(() => {
    try {
      const raw = localStorage.getItem('strmflow_collapsed_pools');
      return raw ? (JSON.parse(raw) as Record<string, boolean>) : {};
    } catch {
      return {};
    }
  });

  const updateCollapsedPools = (
    updater: (prev: Record<string, boolean>) => Record<string, boolean>
  ) => {
    setCollapsedPools((prev) => {
      const next = updater(prev);
      try {
        localStorage.setItem('strmflow_collapsed_pools', JSON.stringify(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  };

  const togglePoolCollapsed = (poolId: string) => {
    updateCollapsedPools((prev) => ({ ...prev, [poolId]: !prev[poolId] }));
  };

  const allCollapsed = pools.length > 0 && pools.every((p) => Boolean(collapsedPools[p.id]));
  const toggleAllPoolsCollapsed = () => {
    const nextVal = !allCollapsed;
    updateCollapsedPools((prev) => {
      const next = { ...prev };
      pools.forEach((p) => {
        next[p.id] = nextVal;
      });
      return next;
    });
  };
  const [copyEmailsModal, setCopyEmailsModal] = useState<{
    poolName: string;
    emails: string[];
  } | null>(null);
  const [loadingCopyPoolId, setLoadingCopyPoolId] = useState('');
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

  // Pool Shared Drive Auth / Full-Chain Cleanup Modal State
  const [authModalState, setAuthModalState] = useState<{
    pool: AccountPool;
    initialTab: 'grant' | 'cleanup';
  } | null>(null);
  const handleOpenAuthModal = (pool: AccountPool, initialTab: 'grant' | 'cleanup' = 'grant') => {
    setAuthModalState({ pool, initialTab });
  };

  const [deletingPool, setDeletingPool] = useState<AccountPool | null>(null);
  const [deletePoolIncludeLocalSas, setDeletePoolIncludeLocalSas] = useState(false);
  const [deletingPoolBusy, setDeletingPoolBusy] = useState(false);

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
      const extra = deletePoolIncludeLocalSas
        ? `，已同步删除 ${res.deleted_sa_count ?? 0} 个本地 SA 记录`
        : '（池内账号记录已保留）';
      notify('info', `已删除号池「${deletingPool.name}」${extra}`);
      setDeletingPool(null);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '删除号池失败'));
    } finally {
      setDeletingPoolBusy(false);
    }
  };
  const [testReports, setTestReports] = useState<
    Record<
      string,
      {
        total: number;
        ok_count: number;
        results: {
          account_id: string;
          name: string;
          email: string;
          ok: boolean;
          latency_ms: number;
          message: string;
        }[];
      }
    >
  >({});

  const openNewPool = () => {
    setEditingPool({
      name: '',
      description: '',
      account_ids: accounts.filter((a) => a.enabled !== false).map((a) => a.id),
      strategy: 'least_inflight',
      cooldown_base_secs: 15,
    });
  };

  const handleSavePool = async () => {
    const current = editingPoolRef.current;
    if (!current || savingRef.current) return;
    if (!current.name.trim()) {
      setPoolFieldErrors({ name: '请填写号池名称' });
      notify('error', '请填写号池名称');
      return;
    }
    setPoolFieldErrors({});
    savingRef.current = true;
    setSaving(true);
    try {
      await accountsApi.savePool({
        ...current,
        name: current.name.trim(),
        description: current.description.trim(),
      });
      notify('success', `号池「${current.name.trim()}」已保存`);
      editingPoolRef.current = null;
      setEditingPoolState(null);
      setEditingPoolBaselineKey(null);
      setPoolFieldErrors({});
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '保存号池失败'));
    } finally {
      savingRef.current = false;
      setSaving(false);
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
          updateCollapsedPools((prev) => (prev[poolId] ? { ...prev, [poolId]: false } : prev));
          if (data.ok_count === data.total) {
            notify('success', `测活完成：${data.ok_count} / ${data.total} 个账号令牌签发正常`);
          } else {
            notify('error', `测活完成：正常 ${data.ok_count}，异常 ${data.total - data.ok_count}`);
          }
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
            const firstSum = data.summary_by_drive[0];
            const desc = firstSum
              ? `${firstSum.drive_name}：管理员 ${firstSum.manager} · 内容管理员 ${firstSum.content_manager} · 查看者 ${firstSum.viewer}${
                  firstSum.no_access > 0 ? ` · 无权限 ${firstSum.no_access}` : ''
                }`
              : `已检测 ${data.drives_probed} 个网盘`;
            notify('success', `权限检测完成（${data.drives_probed} 盘）：${desc}`);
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

  const toggleMember = (aid: string) => {
    if (!editingPool) return;
    const exists = editingPool.account_ids.includes(aid);
    setEditingPool({
      ...editingPool,
      account_ids: exists
        ? editingPool.account_ids.filter((x) => x !== aid)
        : [...editingPool.account_ids, aid],
    });
  };

  return {
    accounts,
    pools,
    drives,
    onRefreshAll: refreshAccountsDomain,
    notify,
    healthMap,
    roleMap,
    accountMap,
    editingPool,
    setEditingPool,
    isEditingPoolDirty,
    poolFieldErrors,
    saving,
    testingPoolId,
    auditingPool,
    setAuditingPool,
    probingRolesPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    collapsedPools,
    togglePoolCollapsed,
    allCollapsed,
    toggleAllPoolsCollapsed,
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
    openNewPool,
    handleSavePool,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
    toggleMember,
    authModalState,
    setAuthModalState,
    handleOpenAuthModal,
  };
}

export type AccountPoolsController = ReturnType<typeof useAccountPools>;
