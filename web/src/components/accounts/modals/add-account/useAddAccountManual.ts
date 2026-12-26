import { useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import { createInitialManualAccount, validateManualAccount } from './addAccountHelpers';
import type { AddAccountBusyState, ManualAccountForm } from './types';

interface UseAddAccountManualOptions {
  submitError: string;
  setSubmitError: (msg: string) => void;
  setBusy: (state: AddAccountBusyState) => void;
  onClose: () => void;
}

export function useAddAccountManual({
  submitError,
  setSubmitError,
  setBusy,
  onClose,
}: UseAddAccountManualOptions) {
  const manualErrors = useFieldErrors<'name' | 'client_id' | 'client_secret' | 'refresh_token'>();
  const [manualAcc, setManualAccState] = useState<ManualAccountForm>(createInitialManualAccount);
  const mountedRef = useRef(true);
  const inFlightRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setManualAcc = (next: ManualAccountForm) => {
    if (next.name !== manualAcc.name) manualErrors.clearField('name');
    if (next.client_id !== manualAcc.client_id) manualErrors.clearField('client_id');
    if (next.client_secret !== manualAcc.client_secret) manualErrors.clearField('client_secret');
    if (next.refresh_token !== manualAcc.refresh_token) manualErrors.clearField('refresh_token');
    setManualAccState(next);
    if (submitError) setSubmitError('');
  };

  const isManualDirty =
    manualAcc.name !== '' ||
    manualAcc.client_id !== '' ||
    manualAcc.client_secret !== '' ||
    manualAcc.refresh_token !== '' ||
    manualAcc.read_only_lock !== true;

  const handleSaveManual = async () => {
    if (inFlightRef.current) return;
    const ok = manualErrors.validate(() => ({
      name: !manualAcc.name.trim() ? '请填写备注名称' : undefined,
      client_id: !manualAcc.client_id.trim() ? '请填写 Client ID' : undefined,
      client_secret: !manualAcc.client_secret.trim() ? '请填写 Client Secret' : undefined,
      refresh_token: !manualAcc.refresh_token.trim() ? '请填写 Refresh Token' : undefined,
    }));
    const errorMsg = validateManualAccount(manualAcc);
    if (!ok || errorMsg) {
      if (errorMsg) notify('error', errorMsg);
      return;
    }
    inFlightRef.current = true;
    setSubmitError('');
    setBusy('manual');
    try {
      await accountsApi.saveAccount(manualAcc);
      if (!mountedRef.current) return;
      onClose();
      notify('success', '账号已保存');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) {
        setBusy('');
      }
    }
  };

  return {
    manualErrors: manualErrors.errors,
    manualAcc,
    setManualAcc,
    isManualDirty,
    handleSaveManual,
  };
}
