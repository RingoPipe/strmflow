import type { AccountDriveRole, GoogleAccount } from '../../../../types/accounts';
import type { OAuthAppDraft } from '../../../../types/config';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
  permsToScopeMode,
  type DriveScopeChoice,
} from '../../oauthScopeHelpers';
import type {
  EditAccountBusyAction,
  EditingAccountState,
  EditReauthSessionState,
} from './editAccountTypes';

export const RCLONE_LOCAL_REDIRECT_URI = 'http://127.0.0.1:53682/';

export const DRIVE_SCOPE_OPTIONS: ReadonlyArray<{ key: DriveScopeChoice; label: string }> = [
  { key: 'readonly', label: '只读 (readonly)' },
  { key: 'readwrite', label: '读写与共享盘管理' },
  { key: 'none', label: '不申请 Drive' },
];

export const DRIVE_ROLE_TARGET_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: 'reader', label: '查看者 (reader · 只读)' },
  { value: 'commenter', label: '评论者 (commenter)' },
  { value: 'writer', label: '贡献者 (writer · 可上传新增)' },
  { value: 'fileOrganizer', label: '内容管理员 (fileOrganizer · 可删改移)' },
  { value: 'organizer', label: '管理员 (organizer · 可拉人改盘)' },
  { value: 'remove', label: '移除个人直加权限 (remove)' },
];

export function resolveDefaultRoleAdminId(
  accountId: string,
  rwAdminAccounts: GoogleAccount[],
  oauthAccounts: GoogleAccount[]
): string {
  return (
    rwAdminAccounts.find((a) => a.id !== accountId)?.id ||
    rwAdminAccounts[0]?.id ||
    oauthAccounts.find((a) => a.id !== accountId)?.id ||
    oauthAccounts[0]?.id ||
    ''
  );
}

export function createInitialEditingAccountState(
  account: GoogleAccount,
  defaultAdminId: string,
  origin: string,
  defaultOAuthRedirectUri?: string,
  reauthSession?: EditReauthSessionState | null
): EditingAccountState {
  const perms = parseAccountOAuthPerms(account);
  const activeSession =
    reauthSession && reauthSession.accountId === account.id ? reauthSession : null;
  return {
    id: account.id,
    name: account.name,
    email: account.email || '',
    auth_type: account.auth_type || 'oauth',
    client_id: '',
    client_secret: '',
    refresh_token: '',
    sa_private_key: '',
    qps_limit: account.qps_limit ? String(account.qps_limit) : '',
    enabled: account.enabled !== false,
    read_only_lock: account.read_only_lock,
    readOnlyLockTouched: false,
    origDriveScope: perms.driveScope,
    origGcpSaBuilder: perms.gcpSaBuilder,
    origOrgGroupAdmin: perms.orgGroupAdmin,
    driveScope: activeSession ? activeSession.driveScope : perms.driveScope,
    gcpSaBuilder: activeSession ? activeSession.gcpSaBuilder : perms.gcpSaBuilder,
    orgGroupAdmin: activeSession ? activeSession.orgGroupAdmin : perms.orgGroupAdmin,
    reauthRedirectUri: activeSession
      ? activeSession.reauthRedirectUri
      : defaultOAuthRedirectUri?.trim() || `${origin}/api/oauth/callback`,
    reauthUrl: activeSession ? activeSession.reauthUrl : '',
    reauthState: activeSession ? activeSession.reauthState : '',
    reauthCallbackInput: activeSession ? activeSession.reauthCallbackInput : '',
    showAdvancedReauth: activeSession ? activeSession.showAdvancedReauth : false,
    roleAdminId: defaultAdminId,
    roleSelectedDriveIds: [],
    roleTarget: 'reader',
    roleResults: [],
  };
}

export function hasOAuthPermsChanged(
  state: Pick<
    EditingAccountState,
    | 'auth_type'
    | 'driveScope'
    | 'origDriveScope'
    | 'gcpSaBuilder'
    | 'origGcpSaBuilder'
    | 'orgGroupAdmin'
    | 'origOrgGroupAdmin'
  >
): boolean {
  return Boolean(
    state.auth_type === 'oauth' &&
    (state.driveScope !== state.origDriveScope ||
      state.gcpSaBuilder !== state.origGcpSaBuilder ||
      state.orgGroupAdmin !== state.origOrgGroupAdmin)
  );
}

export function isEditModalBusy(busy: EditAccountBusyAction): boolean {
  return (
    busy === 'edit' ||
    busy === 'edit_reauth' ||
    busy === 'edit_exchange' ||
    busy === 'edit_drive_roles'
  );
}

export function parseQpsLimit(qpsLimit: string): number | null {
  const qps = qpsLimit.trim() ? Number(qpsLimit.trim()) : null;
  return qps !== null && Number.isFinite(qps) && qps > 0 ? qps : null;
}

export function buildSaveAccountPayload(acc: EditingAccountState) {
  return {
    id: acc.id,
    name: acc.name,
    auth_type: acc.auth_type,
    client_id: acc.client_id,
    client_secret: acc.client_secret,
    refresh_token: acc.refresh_token,
    sa_private_key: acc.sa_private_key,
    qps_limit: parseQpsLimit(acc.qps_limit),
    enabled: acc.enabled,
    ...(acc.readOnlyLockTouched || !acc.id ? { read_only_lock: acc.read_only_lock } : {}),
  };
}

export function buildEditReauthDraft(
  acc: EditingAccountState,
  defaultOrigin: string,
  defaultOAuthRedirectUri?: string
): OAuthAppDraft {
  const perms = {
    driveScope: acc.driveScope,
    gcpSaBuilder: acc.gcpSaBuilder,
    orgGroupAdmin: acc.orgGroupAdmin,
  };
  const customScopes = buildCustomOAuthScopes(perms);
  const scopeMode = permsToScopeMode(perms);
  return {
    account_remark: acc.name.trim(),
    target_account_id: acc.id,
    reuse_account_id: acc.id,
    client_id: acc.client_id.trim(),
    client_secret: acc.client_secret.trim(),
    redirect_uri:
      acc.reauthRedirectUri.trim() ||
      defaultOAuthRedirectUri?.trim() ||
      `${defaultOrigin}/api/oauth/callback`,
    scope_mode: scopeMode,
    custom_scopes: customScopes,
  };
}

export function buildDriveRoleMap(
  accountDriveRoles: AccountDriveRole[]
): Map<string, AccountDriveRole> {
  const map = new Map<string, AccountDriveRole>();
  accountDriveRoles.forEach((r) => map.set(`${r.account_id}::${r.drive_id}`, r));
  return map;
}

export function getDriveRoleActionLabel(action: string): string {
  switch (action) {
    case 'created':
      return '已直加';
    case 'updated':
      return '已更新';
    case 'unchanged':
      return '已是目标角色';
    case 'removed':
      return '已移除直加';
    case 'not_direct':
      return '无直加记录';
    default:
      return '失败';
  }
}
