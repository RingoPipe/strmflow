import type { GoogleAccount } from '../../../../types/accounts';
import { parseAccountOAuthPerms } from '../../oauthScopeHelpers';
import { hasOAuthPermsChanged } from './editAccountHelpers';
import type { EditingAccountState, EditReauthSessionState } from './editAccountTypes';

export interface LiveAccountSnapshot {
  id: string;
  oauth_scopes: GoogleAccount['oauth_scopes'];
  read_only_lock: boolean;
  email: GoogleAccount['email'];
}

export const REAUTH_SESSION_KEYS: ReadonlyArray<keyof EditingAccountState> = [
  'driveScope',
  'gcpSaBuilder',
  'orgGroupAdmin',
  'reauthRedirectUri',
  'reauthUrl',
  'reauthState',
  'reauthCallbackInput',
  'showAdvancedReauth',
];

export function toReauthSession(state: EditingAccountState): EditReauthSessionState {
  return {
    accountId: state.id,
    driveScope: state.driveScope,
    gcpSaBuilder: state.gcpSaBuilder,
    orgGroupAdmin: state.orgGroupAdmin,
    reauthRedirectUri: state.reauthRedirectUri,
    reauthUrl: state.reauthUrl,
    reauthState: state.reauthState,
    reauthCallbackInput: state.reauthCallbackInput,
    showAdvancedReauth: state.showAdvancedReauth,
  };
}

export function normalizeEditingAccountPatch(
  patch: Partial<EditingAccountState>
): Partial<EditingAccountState> {
  const normalizedPatch: Partial<EditingAccountState> = { ...patch };
  if ('read_only_lock' in patch && patch.readOnlyLockTouched === undefined) {
    normalizedPatch.readOnlyLockTouched = true;
  }
  if ('reauthUrl' in patch && patch.reauthUrl === '' && patch.reauthState === undefined) {
    normalizedPatch.reauthState = '';
  }
  return normalizedPatch;
}

export function hasReauthSessionPatchKeys(patch: Partial<EditingAccountState>): boolean {
  return REAUTH_SESSION_KEYS.some((key) => key in patch);
}

export function toLiveAccountSnapshot(account: GoogleAccount): LiveAccountSnapshot {
  return {
    id: account.id,
    oauth_scopes: account.oauth_scopes,
    read_only_lock: account.read_only_lock,
    email: account.email,
  };
}

export interface LiveAccountReconcileParams {
  account: GoogleAccount;
  scopesChanged: boolean;
  lockChanged: boolean;
}

export function isLiveReauthCompleted(
  currentEditing: EditingAccountState,
  account: GoogleAccount,
  scopesChanged: boolean
): boolean {
  if (!scopesChanged) return false;
  const nextPerms = parseAccountOAuthPerms(account);
  return (
    currentEditing.driveScope === nextPerms.driveScope &&
    currentEditing.gcpSaBuilder === nextPerms.gcpSaBuilder &&
    currentEditing.orgGroupAdmin === nextPerms.orgGroupAdmin &&
    Boolean(currentEditing.reauthUrl || currentEditing.reauthState)
  );
}

export function reconcileLiveAccountState(
  prev: EditingAccountState,
  { account, scopesChanged, lockChanged }: LiveAccountReconcileParams
): EditingAccountState {
  const next: EditingAccountState = {
    ...prev,
    email: account.email || prev.email,
  };
  if (scopesChanged) {
    const nextPerms = parseAccountOAuthPerms(account);
    const hadLocalScopeEdits = hasOAuthPermsChanged(prev);
    next.origDriveScope = nextPerms.driveScope;
    next.origGcpSaBuilder = nextPerms.gcpSaBuilder;
    next.origOrgGroupAdmin = nextPerms.orgGroupAdmin;
    const matchesDesired =
      prev.driveScope === nextPerms.driveScope &&
      prev.gcpSaBuilder === nextPerms.gcpSaBuilder &&
      prev.orgGroupAdmin === nextPerms.orgGroupAdmin;
    if (!hadLocalScopeEdits || matchesDesired) {
      next.driveScope = nextPerms.driveScope;
      next.gcpSaBuilder = nextPerms.gcpSaBuilder;
      next.orgGroupAdmin = nextPerms.orgGroupAdmin;
    }
    if (matchesDesired && (prev.reauthUrl || prev.reauthState)) {
      next.reauthUrl = '';
      next.reauthState = '';
      next.reauthCallbackInput = '';
    }
  }
  if (lockChanged && !prev.readOnlyLockTouched) {
    next.read_only_lock = account.read_only_lock;
  }
  return next;
}

export interface EditAccountDirtyContext {
  defaultRedirectUri: string;
  editPermsChanged: boolean;
  hasLiftedActiveReauth: boolean;
}

export function computeEditAccountDirty(
  editingAcc: EditingAccountState,
  account: GoogleAccount,
  { defaultRedirectUri, editPermsChanged, hasLiftedActiveReauth }: EditAccountDirtyContext
): boolean {
  const hasLocalCredentialEdits =
    editingAcc.name !== account.name ||
    editingAcc.client_id !== '' ||
    editingAcc.client_secret !== '' ||
    editingAcc.refresh_token !== '' ||
    editingAcc.sa_private_key !== '' ||
    editingAcc.qps_limit !== (account.qps_limit ? String(account.qps_limit) : '') ||
    editingAcc.enabled !== (account.enabled !== false) ||
    (editingAcc.readOnlyLockTouched && editingAcc.read_only_lock !== account.read_only_lock);
  const hasUnsavedReauthEdits =
    editingAcc.auth_type === 'oauth' &&
    !hasLiftedActiveReauth &&
    (editPermsChanged ||
      editingAcc.reauthRedirectUri !== defaultRedirectUri ||
      editingAcc.reauthCallbackInput.trim() !== '');
  const hasUnsavedRoleSelection =
    editingAcc.roleSelectedDriveIds.length > 0 && editingAcc.roleResults.length === 0;
  return hasLocalCredentialEdits || hasUnsavedReauthEdits || hasUnsavedRoleSelection;
}
