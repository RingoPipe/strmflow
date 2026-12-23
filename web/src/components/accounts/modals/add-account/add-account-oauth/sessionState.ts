import type { GoogleAccount } from '../../../../../types/accounts';
import type { AppConfig, OAuthAppDraft } from '../../../../../types/config';
import { scopeModeToOAuthPerms, type OAuthPermSelection } from '../../../oauthScopeHelpers';
import { buildInitialOAuthDraft } from '../addAccountHelpers';
import type { AddOAuthSessionState } from '../types';
import type { OAuthBaselineState, OAuthFieldKey } from './types';

export function createInitialOAuthBaseline(
  config: AppConfig,
  oauthAccounts: GoogleAccount[],
  initialScopeMode: OAuthAppDraft['scope_mode'] | undefined,
  origin: string
): OAuthBaselineState {
  return {
    draft: buildInitialOAuthDraft(config, oauthAccounts, initialScopeMode, origin),
    perms: scopeModeToOAuthPerms(initialScopeMode || config.oauth_draft?.scope_mode || 'readonly'),
  };
}

export function restoreDraftFromSession(
  baselineDraft: OAuthAppDraft,
  oauthSession?: AddOAuthSessionState | null
): OAuthAppDraft {
  if (!oauthSession) {
    return baselineDraft;
  }
  return {
    ...baselineDraft,
    account_remark: oauthSession.account_remark,
    reuse_account_id: oauthSession.reuse_account_id,
    redirect_uri: oauthSession.redirect_uri,
    scope_mode: oauthSession.scope_mode,
  };
}

export function buildLiftedOAuthSession(
  draft: OAuthAppDraft,
  perms: OAuthPermSelection,
  oauthState: string,
  callbackUrlInput: string
): AddOAuthSessionState {
  return {
    account_remark: draft.account_remark,
    reuse_account_id: draft.reuse_account_id || '',
    redirect_uri: draft.redirect_uri,
    scope_mode: draft.scope_mode,
    perms,
    oauthState,
    callbackUrlInput,
  };
}

export interface OAuthDirtyCheckParams {
  draft: OAuthAppDraft;
  addPerms: OAuthPermSelection;
  callbackUrlInput: string;
  oauthState: string;
  baseline: OAuthBaselineState;
  hasSessionListener: boolean;
}

export function isOAuthDraftDirty({
  draft,
  addPerms,
  callbackUrlInput,
  oauthState,
  baseline,
  hasSessionListener,
}: OAuthDirtyCheckParams): boolean {
  const hasLiftedActiveOAuth = Boolean(oauthState && hasSessionListener);
  const hasClientCredentialEdits =
    draft.client_id !== baseline.draft.client_id ||
    draft.client_secret !== baseline.draft.client_secret;
  const hasDraftEdits =
    draft.account_remark !== baseline.draft.account_remark ||
    (draft.reuse_account_id || '') !== (baseline.draft.reuse_account_id || '') ||
    draft.redirect_uri !== baseline.draft.redirect_uri ||
    addPerms.driveScope !== baseline.perms.driveScope ||
    addPerms.gcpSaBuilder !== baseline.perms.gcpSaBuilder ||
    addPerms.orgGroupAdmin !== baseline.perms.orgGroupAdmin ||
    callbackUrlInput.trim() !== '';

  return hasClientCredentialEdits || (!hasLiftedActiveOAuth && hasDraftEdits);
}

export function shouldInvalidateOAuthState(prev: OAuthAppDraft, next: OAuthAppDraft): boolean {
  return (
    next.redirect_uri !== prev.redirect_uri ||
    next.reuse_account_id !== prev.reuse_account_id ||
    next.client_id !== prev.client_id ||
    next.client_secret !== prev.client_secret
  );
}

export function getClearedOAuthErrorFields(
  prev: OAuthAppDraft,
  next: OAuthAppDraft
): Array<Exclude<OAuthFieldKey, 'callbackUrlInput'>> {
  const fields: Array<Exclude<OAuthFieldKey, 'callbackUrlInput'>> = [];
  if (next.client_id !== prev.client_id || next.reuse_account_id !== prev.reuse_account_id) {
    fields.push('client_id');
  }
  if (
    next.client_secret !== prev.client_secret ||
    next.reuse_account_id !== prev.reuse_account_id
  ) {
    fields.push('client_secret');
  }
  if (next.redirect_uri !== prev.redirect_uri) {
    fields.push('redirect_uri');
  }
  return fields;
}

export function validateOpenOAuthFields(
  draft: OAuthAppDraft,
  config: AppConfig
): Partial<Record<OAuthFieldKey, string | undefined>> {
  const reusingSavedDraft = Boolean(
    config.oauth_draft?.client_id && draft.client_id === config.oauth_draft.client_id
  );
  return {
    client_id: !draft.reuse_account_id && !draft.client_id.trim() ? '请填写 Client ID' : undefined,
    client_secret:
      !draft.reuse_account_id && !reusingSavedDraft && !draft.client_secret.trim()
        ? '请填写 Client Secret'
        : undefined,
    redirect_uri: !draft.redirect_uri.trim() ? '请填写 Redirect URI' : undefined,
  };
}

export function validateExchangeCodeFields(
  callbackUrlInput: string
): Partial<Record<OAuthFieldKey, string | undefined>> {
  return {
    callbackUrlInput: !callbackUrlInput.trim() ? '请粘贴回调 URL 或授权码' : undefined,
  };
}
