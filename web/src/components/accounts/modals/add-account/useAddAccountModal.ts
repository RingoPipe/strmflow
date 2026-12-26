import { useMemo, useState } from 'react';
import { filterOAuthAccounts } from '../../accountFilters';
import type { AddAccountBusyState, AddAccountModalProps, AddAccountTab } from './types';
import { useAddAccountManual } from './useAddAccountManual';
import { useAddAccountOAuth } from './useAddAccountOAuth';
import { useAddAccountRclone } from './useAddAccountRclone';

export function useAddAccountModal({
  config,
  accounts,
  initialScopeMode,
  oauthSession,
  onOAuthSessionChange,
  onClearOAuthSession,
  onClose,
}: AddAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const [addTab, setAddTabState] = useState<AddAccountTab>('oauth');
  const [busy, setBusy] = useState<AddAccountBusyState>('');
  const [submitError, setSubmitError] = useState('');

  const setAddTab = (next: AddAccountTab) => {
    setAddTabState(next);
    setSubmitError('');
  };

  const {
    oauthErrors,
    draft,
    setDraft,
    addPerms,
    handlePermsChange,
    callbackUrlInput,
    setCallbackUrlInput,
    isOAuthDirty,
    handleOpenOAuth,
    handleExchangeCode,
  } = useAddAccountOAuth({
    config,
    oauthAccounts,
    initialScopeMode,
    oauthSession,
    onOAuthSessionChange,
    onClearOAuthSession,
    onClose,
    submitError,
    setSubmitError,
    setBusy,
  });

  const {
    rcloneErrors,
    rcloneConf,
    setRcloneConf,
    rcloneReadonly,
    setRcloneReadonly,
    rcloneAutoDrives,
    setRcloneAutoDrives,
    isRcloneDirty,
    handleImportRclone,
  } = useAddAccountRclone({
    submitError,
    setSubmitError,
    setBusy,
    onClose,
  });

  const { manualErrors, manualAcc, setManualAcc, isManualDirty, handleSaveManual } =
    useAddAccountManual({
      submitError,
      setSubmitError,
      setBusy,
      onClose,
    });

  const isDirty = isOAuthDirty || isRcloneDirty || isManualDirty;

  return {
    oauthAccounts,
    addTab,
    setAddTab,
    busy,
    isBusy: busy !== '',
    isDirty,
    submitError,
    oauthErrors,
    rcloneErrors,
    manualErrors,
    draft,
    setDraft,
    addPerms,
    handlePermsChange,
    callbackUrlInput,
    setCallbackUrlInput,
    rcloneConf,
    setRcloneConf,
    rcloneReadonly,
    setRcloneReadonly,
    rcloneAutoDrives,
    setRcloneAutoDrives,
    manualAcc,
    setManualAcc,
    handleOpenOAuth,
    handleExchangeCode,
    handleImportRclone,
    handleSaveManual,
  };
}
