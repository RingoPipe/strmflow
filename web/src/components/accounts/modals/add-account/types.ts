import type { AppConfig, GoogleAccount, OAuthAppDraft } from '../../../../types';
import type { OAuthPermSelection } from '../../oauthScopeHelpers';

export type AddAccountTab = 'oauth' | 'rclone' | 'manual';

export type AddAccountBusyState = '' | 'oauth' | 'exchange' | 'rclone' | 'manual';

export interface AddOAuthSessionState {
  account_remark: string;
  reuse_account_id: string;
  redirect_uri: string;
  scope_mode: OAuthAppDraft['scope_mode'];
  perms: OAuthPermSelection;
  oauthState: string;
  callbackUrlInput: string;
}

export interface ManualAccountForm {
  name: string;
  client_id: string;
  client_secret: string;
  refresh_token: string;
  read_only_lock: boolean;
}

export interface AddAccountModalProps {
  open?: boolean;
  config: AppConfig;
  accounts: GoogleAccount[];
  initialScopeMode?: OAuthAppDraft['scope_mode'];
  oauthSession?: AddOAuthSessionState | null;
  onOAuthSessionChange?: (session: AddOAuthSessionState) => void;
  onClearOAuthSession?: () => void;
  onClose: () => void;
  onRefreshConfig?: () => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}
