import { useMemo, useState } from 'react';
import type { OAuthAppDraft } from '../../../../types/config';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain, refreshConfig } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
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
}: AddAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const [addTab, setAddTabState] = useState<AddAccountTab>('oauth');
  const [busy, setBusy] = useState<AddAccountBusyState>('');
  const [submitError, setSubmitError] = useState('');
  const oauthErrors = useFieldErrors<
    'client_id' | 'client_secret' | 'redirect_uri' | 'callbackUrlInput'
  >();
  const rcloneErrors = useFieldErrors<'rcloneConf'>();
  const manualErrors = useFieldErrors<'name' | 'client_id' | 'client_secret' | 'refresh_token'>();

  const setAddTab = (next: AddAccountTab) => {
    setAddTabState(next);
    setSubmitError('');
  };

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

  const [rcloneConf, setRcloneConfState] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);

  const [manualAcc, setManualAccState] = useState<ManualAccountForm>(createInitialManualAccount);

  const setRcloneConf = (value: string) => {
    setRcloneConfState(value);
    rcloneErrors.clearField('rcloneConf');
    if (submitError) setSubmitError('');
  };

  const setManualAcc = (next: ManualAccountForm) => {
    if (next.name !== manualAcc.name) manualErrors.clearField('name');
    if (next.client_id !== manualAcc.client_id) manualErrors.clearField('client_id');
    if (next.client_secret !== manualAcc.client_secret) manualErrors.clearField('client_secret');
    if (next.refresh_token !== manualAcc.refresh_token) manualErrors.clearField('refresh_token');
    setManualAccState(next);
    if (submitError) setSubmitError('');
  };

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
    if (next.client_id !== draft.client_id || next.reuse_account_id !== draft.reuse_account_id) {
      oauthErrors.clearField('client_id');
    }
    if (
      next.client_secret !== draft.client_secret ||
      next.reuse_account_id !== draft.reuse_account_id
    ) {
      oauthErrors.clearField('client_secret');
    }
    if (next.redirect_uri !== draft.redirect_uri) {
      oauthErrors.clearField('redirect_uri');
    }
    if (submitError) setSubmitError('');
    setDraftState(next);
    if (invalidatedState !== oauthState) {
      setOauthState(invalidatedState);
    }
    syncLiftedSession(next, addPerms, invalidatedState, callbackUrlInput);
  };

  const setCallbackUrlInput = (next: string) => {
    setCallbackUrlInputState(next);
    oauthErrors.clearField('callbackUrlInput');
    if (submitError) setSubmitError('');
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
    const reusingSavedDraft = Boolean(
      config.oauth_draft?.client_id && draft.client_id === config.oauth_draft.client_id
    );
    const ok = oauthErrors.validate(() => ({
      client_id:
        !draft.reuse_account_id && !draft.client_id.trim() ? '请填写 Client ID' : undefined,
      client_secret:
        !draft.reuse_account_id && !reusingSavedDraft && !draft.client_secret.trim()
          ? '请填写 Client Secret'
          : undefined,
      redirect_uri: !draft.redirect_uri.trim() ? '请填写 Redirect URI' : undefined,
    }));
    if (!ok) return;
    setSubmitError('');
    setBusy('oauth');
    try {
      const submissionDraft = buildOAuthSubmissionDraft(draft, addPerms);
      const res = await accountsApi.generateOAuthUrl(submissionDraft);
      const nextState = res.state || '';
      setOauthState(nextState);
      syncLiftedSession(submissionDraft, addPerms, nextState, callbackUrlInput);
      window.open(res.url, '_blank', 'noopener,noreferrer');
      notify('info', '已打开 Google 授权窗口');
      await Promise.all([refreshAccountsDomain(), refreshConfig()]);
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleExchangeCode = async () => {
    if (
      !oauthErrors.validate(() => ({
        callbackUrlInput: !callbackUrlInput.trim() ? '请粘贴回调 URL 或授权码' : undefined,
      }))
    ) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setSubmitError('');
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
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleImportRclone = async () => {
    if (
      !rcloneErrors.validate(() => ({
        rcloneConf: !rcloneConf.trim() ? '请粘贴 rclone.conf 内容' : undefined,
      }))
    ) {
      notify('error', '请粘贴 rclone.conf 内容');
      return;
    }
    setSubmitError('');
    setBusy('rclone');
    try {
      const res = await accountsApi.importRcloneConf(rcloneConf, rcloneReadonly, rcloneAutoDrives);
      setRcloneConfState('');
      rcloneErrors.clearAll();
      onClose();
      notify('success', `导入账号 ${res.accounts_added} 个，共享盘 ${res.drives_added} 个`);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleSaveManual = async () => {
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
    setSubmitError('');
    setBusy('manual');
    try {
      await accountsApi.saveAccount(manualAcc);
      onClose();
      notify('success', '账号已保存');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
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
    submitError,
    oauthErrors: oauthErrors.errors,
    rcloneErrors: rcloneErrors.errors,
    manualErrors: manualErrors.errors,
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
