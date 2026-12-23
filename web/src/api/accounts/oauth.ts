import type { GoogleAccount } from '../../types/accounts';
import type { OAuthAppDraft } from '../../types/config';
import { req } from '../client';

export const accountsOAuthApi = {
  generateOAuthUrl: (draft: OAuthAppDraft) =>
    req<{ url: string; state: string }>('/api/oauth/url', {
      method: 'POST',
      body: JSON.stringify(draft),
    }),
  exchangeOAuthCode: (code_or_url: string, draft?: OAuthAppDraft, state?: string) =>
    req<GoogleAccount>('/api/oauth/exchange', {
      method: 'POST',
      body: JSON.stringify(
        state?.trim() ? { code_or_url, draft, state: state.trim() } : { code_or_url, draft }
      ),
    }),
  importRcloneConf: (rclone_conf: string, read_only_lock = true, auto_add_team_drives = true) =>
    req<{ accounts_added: number; drives_added: number }>('/api/accounts/import-rclone', {
      method: 'POST',
      body: JSON.stringify({ rclone_conf, read_only_lock, auto_add_team_drives }),
    }),
  importServiceAccounts: (payload: {
    sa_json_text: string;
    name_prefix?: string;
    read_only_lock?: boolean;
    qps_limit?: number | null;
    pool_id?: string;
    new_pool_name?: string;
  }) =>
    req<{ created: number; updated: number; account_ids: string[]; pool_id?: string | null }>(
      '/api/accounts/import-sa',
      { method: 'POST', body: JSON.stringify(payload) }
    ),
};
