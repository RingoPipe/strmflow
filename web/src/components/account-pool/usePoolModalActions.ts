import { useEffect, useRef, useState } from 'react';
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
  const loadingCopyPoolIdRef = useRef('');

  const { run: runCopyEmails } = useAbortableRequest();

  useEffect(() => {
    return () => {
      loadingCopyPoolIdRef.current = '';
    };
  }, []);

  const handleOpenAuthModal = (pool: AccountPool, initialTab: 'grant' | 'cleanup' = 'grant') => {
    setAuthModalState(getPoolAuthModalInitialState(pool, initialTab));
  };

  const handleOpenCopyEmails = async (pool: AccountPool) => {
    if (loadingCopyPoolIdRef.current === pool.id) return;
    loadingCopyPoolIdRef.current = pool.id;
    setLoadingCopyPoolId(pool.id);
    await runCopyEmails((signal) => accountsApi.getPoolSaEmails(pool.id, { signal }), {
      onSuccess: (res) => {
        const emails = Array.isArray(res?.emails) ? res.emails : [];
        if (emails.length === 0) {
          notify('info', `号池「${pool.name}」内没有 Service Account 成员`);
          return;
        }
        setCopyEmailsModal({ poolName: pool.name, emails });
      },
      onError: (e) => {
        notify('error', getErrorMessage(e, '加载 SA 邮箱失败'));
      },
      onFinally: () => {
        loadingCopyPoolIdRef.current = '';
        setLoadingCopyPoolId('');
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
