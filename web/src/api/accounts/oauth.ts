import type { GoogleAccount } from '../../types/accounts';
import type { OAuthAppDraft } from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const accountsOAuthApi = {
  generateOAuthUrl: (draft: OAuthAppDraft, opts?: ApiRequestOptions) =>
    req<{ url: string; state: string }>('/api/oauth/url', {
      method: 'POST',
      body: JSON.stringify(draft),
      ...pickRequestOptions(opts),
    }),
  exchangeOAuthCode: (
    code_or_url: string,
    draft?: OAuthAppDraft,
    state?: string,
    opts?: ApiRequestOptions
  ) =>
    req<GoogleAccount>('/api/oauth/exchange', {
      method: 'POST',
      body: JSON.stringify(
        state?.trim() ? { code_or_url, draft, state: state.trim() } : { code_or_url, draft }
      ),
      ...pickRequestOptions(opts),
    }),
  importRcloneConf: (
    rclone_conf: string,
    read_only_lock = true,
    auto_add_team_drives = true,
    opts?: ApiRequestOptions
  ) =>
    req<{ accounts_added: number; drives_added: number }>('/api/accounts/import-rclone', {
      method: 'POST',
      body: JSON.stringify({ rclone_conf, read_only_lock, auto_add_team_drives }),
      ...pickRequestOptions(opts),
    }),
  importServiceAccounts: (
    payload: {
      sa_json_text: string;
      name_prefix?: string;
      read_only_lock?: boolean;
      qps_limit?: number | null;
      pool_id?: string;
      new_pool_name?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<{ created: number; updated: number; account_ids: string[]; pool_id?: string | null }>(
      '/api/accounts/import-sa',
      { method: 'POST', body: JSON.stringify(payload), ...pickRequestOptions(opts) }
    ),
};
