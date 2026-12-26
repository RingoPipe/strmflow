import type { GoogleAccount } from '../../types/accounts';
import type { OAuthAppDraft } from '../../types/config';

export type DriveScopeChoice = 'readonly' | 'readwrite' | 'none';

export interface OAuthPermSelection {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
}

export function parseAccountOAuthPerms(acc: GoogleAccount): OAuthPermSelection {
  const raw = (acc.oauth_scopes || '').trim();
  const tokens = raw
    .split(/\s+/)
    .map((t) => t.toLowerCase())
    .filter(Boolean);
  let driveScope: DriveScopeChoice;
  if (tokens.includes('https://www.googleapis.com/auth/drive')) {
    driveScope = 'readwrite';
  } else if (tokens.includes('https://www.googleapis.com/auth/drive.readonly')) {
    driveScope = 'readonly';
  } else if (tokens.length === 0) {
    // Legacy OAuth accounts without stored oauth_scopes infer Drive mode from read_only_lock
    driveScope = acc.read_only_lock ? 'readonly' : 'readwrite';
  } else {
    driveScope = 'none';
  }
  return {
    driveScope,
    gcpSaBuilder: tokens.some(
      (t) => t === 'https://www.googleapis.com/auth/cloud-platform' || t === 'cloud-platform'
    ),
    orgGroupAdmin: tokens.some(
      (t) =>
        t === 'https://www.googleapis.com/auth/admin.directory.group' ||
        t === 'https://www.googleapis.com/auth/cloud-identity.groups' ||
        t === 'admin.directory.group' ||
        t === 'cloud-identity.groups'
    ),
  };
}

export function buildCustomOAuthScopes(perms: OAuthPermSelection): string[] {
  const scopes: string[] = [];
  if (perms.driveScope === 'readonly') {
    scopes.push('https://www.googleapis.com/auth/drive.readonly');
  } else if (perms.driveScope === 'readwrite') {
    scopes.push('https://www.googleapis.com/auth/drive');
  }
  if (perms.gcpSaBuilder) {
    scopes.push('https://www.googleapis.com/auth/cloud-platform');
  }
  if (perms.orgGroupAdmin) {
    scopes.push(
      'https://www.googleapis.com/auth/admin.directory.group',
      'https://www.googleapis.com/auth/apps.groups.settings',
      'https://www.googleapis.com/auth/cloud-identity.groups'
    );
  }
  return scopes;
}

export function scopeModeToOAuthPerms(scopeMode: string): OAuthPermSelection {
  switch (scopeMode) {
    case 'readwrite':
      return { driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: false };
    case 'gcp_sa_builder':
      return { driveScope: 'none', gcpSaBuilder: true, orgGroupAdmin: false };
    case 'org_group_admin':
      return { driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: true };
    case 'full_admin_all':
      return { driveScope: 'readwrite', gcpSaBuilder: true, orgGroupAdmin: true };
    default:
      return { driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false };
  }
}

export function permsToScopeMode(perms: OAuthPermSelection): OAuthAppDraft['scope_mode'] {
  if (perms.driveScope === 'readwrite') {
    return perms.gcpSaBuilder || perms.orgGroupAdmin ? 'full_admin_all' : 'readwrite';
  }
  if (perms.gcpSaBuilder) return 'gcp_sa_builder';
  if (perms.orgGroupAdmin) return 'org_group_admin';
  return 'readonly';
}
