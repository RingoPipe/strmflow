import { useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { AccountPool } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import { formatDeletePoolToast } from './accountPoolHelpers';

export function usePoolDeleteAction() {
  const [deletingPool, setDeletingPool] = useState<AccountPool | null>(null);
  const [deletePoolIncludeLocalSas, setDeletePoolIncludeLocalSas] = useState(false);
  const [deletingPoolBusy, setDeletingPoolBusy] = useState(false);
  const busyRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleConfirmDeletePool = async () => {
    if (!deletingPool || busyRef.current) return;
    const targetPool = deletingPool;
    const includeLocalSas = deletePoolIncludeLocalSas;
    busyRef.current = true;
    setDeletingPoolBusy(true);
    try {
      const res = await accountsApi.deletePool(targetPool.id, includeLocalSas);
      notify('info', formatDeletePoolToast(targetPool.name, includeLocalSas, res.deleted_sa_count));
      if (mountedRef.current) {
        setDeletingPool(null);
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
