import { useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { notify } from '../../stores/toastStore';
import type { AccountPool } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import { getPoolAuthModalInitialState } from './accountPoolHelpers';

export function usePoolModalActions() {
  const [auditingPool, setAuditingPool] = useState<AccountPool | null>(null);
  const [copyEmailsModal, setCopyEmailsModal] = useState<{
    poolName: string;
    emails: string[];
  } | null>(null);
  const [loadingCopyPoolId, setLoadingCopyPoolId] = useState('');
  const [authModalState, setAuthModalState] = useState<{
    pool: AccountPool;
    initialTab: 'grant' | 'cleanup';
  } | null>(null);

  const { run: runCopyEmails } = useAbortableRequest();
  const copyEmailsReqIdRef = useRef(0);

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

  return {
    auditingPool,
    setAuditingPool,
    copyEmailsModal,
    setCopyEmailsModal,
    loadingCopyPoolId,
    authModalState,
    setAuthModalState,
    handleOpenAuthModal,
    handleOpenCopyEmails,
  };
}
