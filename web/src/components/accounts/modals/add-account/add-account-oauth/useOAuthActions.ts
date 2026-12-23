import { accountsApi } from '../../../../../api/accounts';
import { refreshAccountsDomain, refreshConfig } from '../../../../../stores/appDomainsStore';
import { notify } from '../../../../../stores/toastStore';
import type { AppConfig, OAuthAppDraft } from '../../../../../types/config';
import { getErrorMessage } from '../../../../../utils/error';
import { buildCustomOAuthScopes, type OAuthPermSelection } from '../../../oauthScopeHelpers';
import { buildOAuthSubmissionDraft } from '../addAccountHelpers';
import type { AddAccountBusyState } from '../types';
import { validateExchangeCodeFields, validateOpenOAuthFields } from './sessionState';
import type { OAuthFieldKey } from './types';

interface UseOAuthActionsOptions {
  config: AppConfig;
  draft: OAuthAppDraft;
  addPerms: OAuthPermSelection;
  oauthState: string;
  callbackUrlInput: string;
  validateFields: (build: () => Partial<Record<OAuthFieldKey, string | undefined>>) => boolean;
  setOauthState: (state: string) => void;
  setCallbackUrlInputState: (value: string) => void;
  syncLiftedSession: (
    nextDraft: OAuthAppDraft,
    nextPerms: OAuthPermSelection,
    nextState: string,
    nextCallbackInput: string
  ) => void;
  onClearOAuthSession?: () => void;
  onClose: () => void;
  setSubmitError: (msg: string) => void;
  setBusy: (state: AddAccountBusyState) => void;
}

export function useOAuthActions({
  config,
  draft,
  addPerms,
  oauthState,
  callbackUrlInput,
  validateFields,
  setOauthState,
  setCallbackUrlInputState,
  syncLiftedSession,
  onClearOAuthSession,
  onClose,
  setSubmitError,
  setBusy,
}: UseOAuthActionsOptions) {
  const handleOpenOAuth = async () => {
    if (buildCustomOAuthScopes(addPerms).length === 0) {
      notify('error', '请至少选择一项 OAuth 授权权限');
      return;
    }
    const ok = validateFields(() => validateOpenOAuthFields(draft, config));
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
    if (!validateFields(() => validateExchangeCodeFields(callbackUrlInput))) {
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
    handleOpenOAuth,
    handleExchangeCode,
  };
}
