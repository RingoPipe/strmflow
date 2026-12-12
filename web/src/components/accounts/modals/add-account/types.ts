import type { AppConfig, GoogleAccount, OAuthAppDraft } from '../../../../types';

export type AddAccountTab = 'oauth' | 'rclone' | 'manual';

export type AddAccountBusyState = '' | 'oauth' | 'exchange' | 'rclone' | 'manual';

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
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}
