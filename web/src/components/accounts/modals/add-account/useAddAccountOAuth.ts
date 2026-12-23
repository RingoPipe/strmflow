import { useState } from 'react';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import type { OAuthAppDraft } from '../../../../types/config';
import { permsToScopeMode, type OAuthPermSelection } from '../../oauthScopeHelpers';
import {
  buildLiftedOAuthSession,
  createInitialOAuthBaseline,
  getClearedOAuthErrorFields,
  isOAuthDraftDirty,
  restoreDraftFromSession,
  shouldInvalidateOAuthState,
} from './add-account-oauth/sessionState';
import type { OAuthFieldKey, UseAddAccountOAuthOptions } from './add-account-oauth/types';
import { useOAuthActions } from './add-account-oauth/useOAuthActions';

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
  const oauthErrors = useFieldErrors<OAuthFieldKey>();

  const [initialOAuthBaseline] = useState(() =>
    createInitialOAuthBaseline(config, oauthAccounts, initialScopeMode, window.location.origin)
  );

  const [draft, setDraftState] = useState<OAuthAppDraft>(() =>
    restoreDraftFromSession(initialOAuthBaseline.draft, oauthSession)
  );
  const [addPerms, setAddPerms] = useState<OAuthPermSelection>(() =>
    oauthSession ? oauthSession.perms : initialOAuthBaseline.perms
  );
  const [oauthState, setOauthState] = useState<string>(() => oauthSession?.oauthState || '');
  const [callbackUrlInput, setCallbackUrlInputState] = useState(
    () => oauthSession?.callbackUrlInput || ''
  );

  const isOAuthDirty = isOAuthDraftDirty({
    draft,
    addPerms,
    callbackUrlInput,
    oauthState,
    baseline: initialOAuthBaseline,
    hasSessionListener: Boolean(onOAuthSessionChange),
  });

  const syncLiftedSession = (
    nextDraft: OAuthAppDraft,
    nextPerms: OAuthPermSelection,
    nextState: string,
    nextCallbackInput: string
  ) => {
    onOAuthSessionChange?.(
      buildLiftedOAuthSession(nextDraft, nextPerms, nextState, nextCallbackInput)
    );
  };

  const setDraft = (next: OAuthAppDraft) => {
    const invalidatedState = shouldInvalidateOAuthState(draft, next) ? '' : oauthState;
    for (const field of getClearedOAuthErrorFields(draft, next)) {
      oauthErrors.clearField(field);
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

  const { handleOpenOAuth, handleExchangeCode } = useOAuthActions({
    config,
    draft,
    addPerms,
    oauthState,
    callbackUrlInput,
    validateFields: oauthErrors.validate,
    setOauthState,
    setCallbackUrlInputState,
    syncLiftedSession,
    onClearOAuthSession,
    onClose,
    setSubmitError,
    setBusy,
  });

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
