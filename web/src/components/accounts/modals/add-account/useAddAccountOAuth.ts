import { useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain, refreshConfig } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import type { GoogleAccount } from '../../../../types/accounts';
import type { AppConfig, OAuthAppDraft } from '../../../../types/config';
import { getErrorMessage } from '../../../../utils/error';
import {
  buildCustomOAuthScopes,
  permsToScopeMode,
  scopeModeToOAuthPerms,
  type OAuthPermSelection,
} from '../../oauthScopeHelpers';
import { buildInitialOAuthDraft, buildOAuthSubmissionDraft } from './addAccountHelpers';
import type { AddAccountBusyState, AddOAuthSessionState } from './types';

interface UseAddAccountOAuthOptions {
  config: AppConfig;
  oauthAccounts: GoogleAccount[];
  initialScopeMode?: OAuthAppDraft['scope_mode'];
  oauthSession?: AddOAuthSessionState | null;
  onOAuthSessionChange?: (session: AddOAuthSessionState) => void;
  onClearOAuthSession?: () => void;
  onClose: () => void;
  submitError: string;
  setSubmitError: (msg: string) => void;
  setBusy: (state: AddAccountBusyState) => void;
}

export function useAddAccountOAuth({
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
}: UseAddAccountOAuthOptions) {
  const oauthErrors = useFieldErrors<
    'client_id' | 'client_secret' | 'redirect_uri' | 'callbackUrlInput'
  >();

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

  return {
    oauthErrors: oauthErrors.errors,
    draft,
    setDraft,
    addPerms,
    handlePermsChange,
    callbackUrlInput,
    setCallbackUrlInput,
    isOAuthDirty,
    handleOpenOAuth,
    handleExchangeCode,
  };
}
