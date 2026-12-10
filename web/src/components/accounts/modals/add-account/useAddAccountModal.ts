import { useMemo, useState } from 'react';
import type { OAuthAppDraft } from '../../../../types';
import { accountsApi } from '../../../../api/accounts';
import { getErrorMessage } from '../../../../utils/error';
import { filterOAuthAccounts } from '../../accountFilters';
import {
  buildCustomOAuthScopes,
  permsToScopeMode,
  scopeModeToOAuthPerms,
  type OAuthPermSelection,
} from '../../oauthScopeHelpers';
import {
  buildInitialOAuthDraft,
  buildOAuthSubmissionDraft,
  createInitialManualAccount,
  validateManualAccount,
} from './addAccountHelpers';
import type {
  AddAccountBusyState,
  AddAccountModalProps,
  AddAccountTab,
  ManualAccountForm,
} from './types';

export function useAddAccountModal({
  config,
  accounts,
  initialScopeMode,
  onClose,
  onRefreshAll,
  notify,
}: AddAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const [addTab, setAddTab] = useState<AddAccountTab>('oauth');
  const [busy, setBusy] = useState<AddAccountBusyState>('');

  const [draft, setDraft] = useState<OAuthAppDraft>(() =>
    buildInitialOAuthDraft(config, oauthAccounts, initialScopeMode, window.location.origin)
  );
  const [addPerms, setAddPerms] = useState<OAuthPermSelection>(() =>
    scopeModeToOAuthPerms(initialScopeMode || config.oauth_draft?.scope_mode || 'readonly')
  );
  const [callbackUrlInput, setCallbackUrlInput] = useState('');

  const [rcloneConf, setRcloneConf] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);

  const [manualAcc, setManualAcc] = useState<ManualAccountForm>(createInitialManualAccount);

  const handlePermsChange = (next: OAuthPermSelection) => {
    setAddPerms(next);
    setDraft((prev) => ({ ...prev, scope_mode: permsToScopeMode(next) }));
  };

  const handleOpenOAuth = async () => {
    if (buildCustomOAuthScopes(addPerms).length === 0) {
      notify('error', '请至少选择一项 OAuth 授权权限');
      return;
    }
    setBusy('oauth');
    try {
      const res = await accountsApi.generateOAuthUrl(buildOAuthSubmissionDraft(draft, addPerms));
      window.open(res.url, '_blank', 'noopener,noreferrer');
      notify('info', '已打开 Google 授权窗口');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleExchangeCode = async () => {
    if (!callbackUrlInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('exchange');
    try {
      const acc = await accountsApi.exchangeOAuthCode(
        callbackUrlInput.trim(),
        buildOAuthSubmissionDraft(draft, addPerms)
      );
      setCallbackUrlInput('');
      onClose();
      notify('success', `已绑定账号 ${acc.email || acc.name}`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleImportRclone = async () => {
    if (!rcloneConf.trim()) {
      notify('error', '请粘贴 rclone.conf 内容');
      return;
    }
    setBusy('rclone');
    try {
      const res = await accountsApi.importRcloneConf(rcloneConf, rcloneReadonly, rcloneAutoDrives);
      setRcloneConf('');
      onClose();
      notify('success', `导入账号 ${res.accounts_added} 个，共享盘 ${res.drives_added} 个`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleSaveManual = async () => {
    const errorMsg = validateManualAccount(manualAcc);
    if (errorMsg) {
      notify('error', errorMsg);
      return;
    }
    setBusy('manual');
    try {
      await accountsApi.saveAccount(manualAcc);
      onClose();
      notify('success', '账号已保存');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  return {
    oauthAccounts,
    addTab,
    setAddTab,
    isBusy: busy !== '',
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
