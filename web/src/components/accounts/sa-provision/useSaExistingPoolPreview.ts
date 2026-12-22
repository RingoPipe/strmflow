import { useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { notify } from '../../../stores/toastStore';
import type { AccountPool } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import type { SaProvisionFieldKey } from './saProvisionHelpers';

interface UseSaExistingPoolPreviewParams {
  pools: AccountPool[];
  clearField: (field: SaProvisionFieldKey) => void;
}

export function useSaExistingPoolPreview({ pools, clearField }: UseSaExistingPoolPreviewParams) {
  const [existingPoolId, setExistingPoolId] = useState(pools[0]?.id || '');
  const [poolEmailsPreview, setPoolEmailsPreview] = useState<string[] | null>(null);
  const {
    loading: loadingPoolEmails,
    run: runLoadPoolEmails,
    cancel: cancelLoadPoolEmails,
  } = useAbortableRequest();

  const handleExistingPoolChange = (nextPoolId: string) => {
    cancelLoadPoolEmails();
    setExistingPoolId(nextPoolId);
    clearField('existingPoolId');
    setPoolEmailsPreview(null);
  };

  const handleLoadExistingPoolEmails = async (pid: string) => {
    if (!pid) return;
    await runLoadPoolEmails((signal) => accountsApi.getPoolSaEmails(pid, { signal }), {
      onSuccess: (res) => {
        setPoolEmailsPreview(res.emails);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  return {
    existingPoolId,
    poolEmailsPreview,
    loadingPoolEmails,
    handleExistingPoolChange,
    handleLoadExistingPoolEmails,
  };
}
