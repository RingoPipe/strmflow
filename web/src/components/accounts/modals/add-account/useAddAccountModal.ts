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
  oauthSession,
  onOAuthSessionChange,
  onClearOAuthSession,
  onClose,
  onRefreshConfig,
  onRefreshAll,
  notify,
}: AddAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const [addTab, setAddTab] = useState<AddAccountTab>('oauth');
  const [busy, setBusy] = useState<AddAccountBusyState>('');

  const [initialOAuthBaseline] = useState(() => ({
    draft: buildInitialOAuthDraft(config, oauthAccounts, initialScopeMode, window.location.origin),
    perms: scopeModeToOAuthPerms(initialScopeMode || config.oauth_draft?.scope_mode || 'readonly'),
  }));

  const [draft, setDraftState] = useState<OAuthAppDraft>(() => {
    if (!oauthSession) {
      return initialOAuthBaseline.draft;
    }
    return {
      ...initialOAuthBaseline.draft,
      account_remark: oauthSession.account_remark,
      reuse_account_id: oauthSession.reuse_account_id,
      redirect_uri: oauthSession.redirect_uri,
      scope_mode: oauthSession.scope_mode,
    };
  });
  const [addPerms, setAddPerms] = useState<OAuthPermSelection>(() =>
    oauthSession ? oauthSession.perms : initialOAuthBaseline.perms
  );
  const [oauthState, setOauthState] = useState<string>(() => oauthSession?.oauthState || '');
  const [callbackUrlInput, setCallbackUrlInputState] = useState(
    () => oauthSession?.callbackUrlInput || ''
  );

  const [rcloneConf, setRcloneConf] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);

  const [manualAcc, setManualAcc] = useState<ManualAccountForm>(createInitialManualAccount);

  const hasLiftedActiveOAuth = Boolean(oauthState && onOAuthSessionChange);
  const hasOAuthClientCredentialEdits =
    draft.client_id !== initialOAuthBaseline.draft.client_id ||
    draft.client_secret !== initialOAuthBaseline.draft.client_secret;
  const hasOAuthDraftEdits =
    draft.account_remark !== initialOAuthBaseline.draft.account_remark ||
    (draft.reuse_account_id || '') !== (initialOAuthBaseline.draft.reuse_account_id || '') ||
    draft.redirect_uri !== initialOAuthBaseline.draft.redirect_uri ||
    addPerms.driveScope !== initialOAuthBaseline.perms.driveScope ||
    addPerms.gcpSaBuilder !== initialOAuthBaseline.perms.gcpSaBuilder ||
    addPerms.orgGroupAdmin !== initialOAuthBaseline.perms.orgGroupAdmin ||
    callbackUrlInput.trim() !== '';
  const isOAuthDirty =
    hasOAuthClientCredentialEdits || (!hasLiftedActiveOAuth && hasOAuthDraftEdits);
  const isRcloneDirty =
    rcloneConf.trim() !== '' || rcloneReadonly !== true || rcloneAutoDrives !== true;
  const isManualDirty =
    manualAcc.name !== '' ||
    manualAcc.client_id !== '' ||
    manualAcc.client_secret !== '' ||
    manualAcc.refresh_token !== '' ||
    manualAcc.read_only_lock !== true;
  const isDirty = isOAuthDirty || isRcloneDirty || isManualDirty;

  const syncLiftedSession = (
    nextDraft: OAuthAppDraft,
    nextPerms: OAuthPermSelection,
    nextState: string,
    nextCallbackInput: string
  ) => {
    onOAuthSessionChange?.({
      account_remark: nextDraft.account_remark,
      reuse_account_id: nextDraft.reuse_account_id || '',
      redirect_uri: nextDraft.redirect_uri,
      scope_mode: nextDraft.scope_mode,
      perms: nextPerms,
      oauthState: nextState,
      callbackUrlInput: nextCallbackInput,
    });
  };

  const setDraft = (next: OAuthAppDraft) => {
    const invalidatedState =
      next.redirect_uri !== draft.redirect_uri ||
      next.reuse_account_id !== draft.reuse_account_id ||
      next.client_id !== draft.client_id ||
      next.client_secret !== draft.client_secret
        ? ''
        : oauthState;
    setDraftState(next);
    if (invalidatedState !== oauthState) {
      setOauthState(invalidatedState);
    }
    syncLiftedSession(next, addPerms, invalidatedState, callbackUrlInput);
  };

  const setCallbackUrlInput = (next: string) => {
    setCallbackUrlInputState(next);
    syncLiftedSession(draft, addPerms, oauthState, next);
  };

  const handlePermsChange = (next: OAuthPermSelection) => {
    const nextDraft = { ...draft, scope_mode: permsToScopeMode(next) };
    setAddPerms(next);
    setDraftState(nextDraft);
    setOauthState('');
    syncLiftedSession(nextDraft, next, '', callbackUrlInput);
  };

  const handleOpenOAuth = async () => {
    if (buildCustomOAuthScopes(addPerms).length === 0) {
      notify('error', '请至少选择一项 OAuth 授权权限');
      return;
    }
    setBusy('oauth');
    try {
      const submissionDraft = buildOAuthSubmissionDraft(draft, addPerms);
      const res = await accountsApi.generateOAuthUrl(submissionDraft);
      const nextState = res.state || '';
      setOauthState(nextState);
      syncLiftedSession(submissionDraft, addPerms, nextState, callbackUrlInput);
      window.open(res.url, '_blank', 'noopener,noreferrer');
      notify('info', '已打开 Google 授权窗口');
      await Promise.all([onRefreshAll(), onRefreshConfig?.()]);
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
      const submissionDraft = buildOAuthSubmissionDraft(draft, addPerms);
      const acc = oauthState
        ? await accountsApi.exchangeOAuthCode(callbackUrlInput.trim(), submissionDraft, oauthState)
        : await accountsApi.exchangeOAuthCode(callbackUrlInput.trim(), submissionDraft);
      setCallbackUrlInputState('');
      setOauthState('');
      onClearOAuthSession?.();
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
    isDirty,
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
