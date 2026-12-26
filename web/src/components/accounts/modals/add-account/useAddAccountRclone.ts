import { useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import type { AddAccountBusyState } from './types';

interface UseAddAccountRcloneOptions {
  submitError: string;
  setSubmitError: (msg: string) => void;
  setBusy: (state: AddAccountBusyState) => void;
  onClose: () => void;
}

export function useAddAccountRclone({
  submitError,
  setSubmitError,
  setBusy,
  onClose,
}: UseAddAccountRcloneOptions) {
  const rcloneErrors = useFieldErrors<'rcloneConf'>();
  const [rcloneConf, setRcloneConfState] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);
  const mountedRef = useRef(true);
  const inFlightRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setRcloneConf = (value: string) => {
    setRcloneConfState(value);
    rcloneErrors.clearField('rcloneConf');
    if (submitError) setSubmitError('');
  };

  const isRcloneDirty =
    rcloneConf.trim() !== '' || rcloneReadonly !== true || rcloneAutoDrives !== true;

  const handleImportRclone = async () => {
    if (inFlightRef.current) return;
    if (
      !rcloneErrors.validate(() => ({
        rcloneConf: !rcloneConf.trim() ? '请粘贴 rclone.conf 内容' : undefined,
      }))
    ) {
      notify('error', '请粘贴 rclone.conf 内容');
      return;
    }
    inFlightRef.current = true;
    setSubmitError('');
    setBusy('rclone');
    try {
      const res = await accountsApi.importRcloneConf(rcloneConf, rcloneReadonly, rcloneAutoDrives);
      if (!mountedRef.current) return;
      setRcloneConfState('');
      rcloneErrors.clearAll();
      onClose();
      notify('success', `导入账号 ${res.accounts_added} 个，共享盘 ${res.drives_added} 个`);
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
    rcloneErrors: rcloneErrors.errors,
    rcloneConf,
    setRcloneConf,
    rcloneReadonly,
    setRcloneReadonly,
    rcloneAutoDrives,
    setRcloneAutoDrives,
    isRcloneDirty,
    handleImportRclone,
  };
}
