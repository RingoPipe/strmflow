import { useCallback, useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { AccountPool } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import { formatDeletePoolToast } from './accountPoolHelpers';

export function usePoolDeleteAction() {
  const [deletingPool, setDeletingPoolState] = useState<AccountPool | null>(null);
  const [deletePoolIncludeLocalSas, setDeletePoolIncludeLocalSasState] = useState(false);
  const [deletingPoolBusy, setDeletingPoolBusy] = useState(false);
  const deletingPoolRef = useRef<AccountPool | null>(deletingPool);
  deletingPoolRef.current = deletingPool;
  const includeLocalSasRef = useRef(deletePoolIncludeLocalSas);
  includeLocalSasRef.current = deletePoolIncludeLocalSas;
  const busyRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setDeletingPool = useCallback((next: AccountPool | null) => {
    if (busyRef.current) return;
    deletingPoolRef.current = next;
    setDeletingPoolState(next);
  }, []);

  const setDeletePoolIncludeLocalSas = useCallback((next: boolean) => {
    if (busyRef.current) return;
    includeLocalSasRef.current = next;
    setDeletePoolIncludeLocalSasState(next);
  }, []);

  const handleConfirmDeletePool = async () => {
    const targetPool = deletingPoolRef.current;
    if (!targetPool || busyRef.current) return;
    const includeLocalSas = includeLocalSasRef.current;
    busyRef.current = true;
    setDeletingPoolBusy(true);
    try {
      const res = await accountsApi.deletePool(targetPool.id, includeLocalSas);
      notify('info', formatDeletePoolToast(targetPool.name, includeLocalSas, res.deleted_sa_count));
      deletingPoolRef.current = null;
      if (mountedRef.current) {
        setDeletingPoolState(null);
      }
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '删除号池失败'));
    } finally {
      busyRef.current = false;
      if (mountedRef.current) {
        setDeletingPoolBusy(false);
      }
    }
  };

  return {
    deletingPool,
    setDeletingPool,
    deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas,
    deletingPoolBusy,
    handleConfirmDeletePool,
  };
}
