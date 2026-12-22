import type { GoogleAccount } from '../../../../types/accounts';
import type { AppConfig, OAuthAppDraft } from '../../../../types/config';
import {
  buildCustomOAuthScopes,
  permsToScopeMode,
  type DriveScopeChoice,
  type OAuthPermSelection,
} from '../../oauthScopeHelpers';
import type { AddAccountTab, ManualAccountForm } from './types';

export const DESKTOP_REDIRECT_URI = 'http://127.0.0.1:53682/';

export const ADD_ACCOUNT_TABS: { key: AddAccountTab; label: string }[] = [
  { key: 'oauth', label: 'Google OAuth 在线授权' },
  { key: 'rclone', label: '导入 rclone.conf' },
  { key: 'manual', label: '手动录入 Token' },
];

export const DRIVE_SCOPE_OPTIONS: readonly { key: DriveScopeChoice; label: string }[] = [
  { key: 'readonly', label: '只读 (readonly)' },
  { key: 'readwrite', label: '读写与共享盘管理' },
  { key: 'none', label: '不申请 Drive' },
];

export function resolveDefaultAccountRemark(
  initialScopeMode?: OAuthAppDraft['scope_mode'],
  savedRemark?: string
): string {
  if (!initialScopeMode) {
    return savedRemark || 'Google 账号';
  }
  switch (initialScopeMode) {
    case 'gcp_sa_builder':
      return 'GCP SA 建号账号';
    case 'org_group_admin':
      return '域名群组管理员';
    case 'readwrite':
      return '共享盘管理员账号';
    default:
      return 'Google 账号';
  }
}

export function buildInitialOAuthDraft(
  config: AppConfig,
  oauthAccounts: GoogleAccount[],
  initialScopeMode: OAuthAppDraft['scope_mode'] | undefined,
  origin: string
): OAuthAppDraft {
  const scopeMode = initialScopeMode || config.oauth_draft?.scope_mode || 'readonly';
  const defaultRemark = resolveDefaultAccountRemark(
    initialScopeMode,
    config.oauth_draft?.account_remark
  );
  const reuseAccountId = initialScopeMode
    ? config.oauth_draft?.reuse_account_id || oauthAccounts[0]?.id || ''
    : config.oauth_draft?.reuse_account_id || '';
  const globalDefaultRedirect = config.server?.oauth_redirect_uri?.trim() || '';
  return {
    account_remark: defaultRemark,
    reuse_account_id: reuseAccountId,
    client_id: config.oauth_draft?.client_id || '',
    client_secret: config.oauth_draft?.client_secret || '',
    redirect_uri:
      globalDefaultRedirect || config.oauth_draft?.redirect_uri || `${origin}/api/oauth/callback`,
    scope_mode: scopeMode,
  };
}

export function buildOAuthSubmissionDraft(
  draft: OAuthAppDraft,
  perms: OAuthPermSelection
): OAuthAppDraft {
  return {
    ...draft,
    scope_mode: permsToScopeMode(perms),
    custom_scopes: buildCustomOAuthScopes(perms),
  };
}

export function createInitialManualAccount(): ManualAccountForm {
  return {
    name: '',
    client_id: '',
    client_secret: '',
    refresh_token: '',
    read_only_lock: true,
  };
}

export function validateManualAccount(acc: ManualAccountForm): string | null {
  if (
    !acc.name.trim() ||
    !acc.client_id.trim() ||
    !acc.client_secret.trim() ||
    !acc.refresh_token.trim()
  ) {
    return '请填写完整字段';
  }
  return null;
}
