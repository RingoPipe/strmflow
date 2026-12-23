import type { GoogleAccount } from '../../../../../types/accounts';
import type { AppConfig, OAuthAppDraft } from '../../../../../types/config';
import type { OAuthPermSelection } from '../../../oauthScopeHelpers';
import type { AddAccountBusyState, AddOAuthSessionState } from '../types';

export type OAuthFieldKey = 'client_id' | 'client_secret' | 'redirect_uri' | 'callbackUrlInput';

export interface OAuthBaselineState {
  draft: OAuthAppDraft;
  perms: OAuthPermSelection;
}

export interface UseAddAccountOAuthOptions {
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
