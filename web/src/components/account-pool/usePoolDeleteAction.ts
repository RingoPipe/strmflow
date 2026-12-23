import { useState } from 'react';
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

  return {
    deletingPool,
    setDeletingPool,
    deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas,
    deletingPoolBusy,
    handleConfirmDeletePool,
  };
}
