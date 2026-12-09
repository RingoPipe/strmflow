import type { GoogleAccount } from '../types';

export type DriveScopeChoice = 'readonly' | 'readwrite' | 'none';

export interface AccountOAuthPerms {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
}

export function parseAccountOAuthPerms(acc: GoogleAccount): AccountOAuthPerms {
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
  const low = raw.toLowerCase();
  return {
    driveScope,
    gcpSaBuilder: low.includes('cloud-platform'),
    orgGroupAdmin:
      low.includes('admin.directory.group') || low.includes('cloud-identity.groups'),
  };
}

export function buildCustomOAuthScopes(perms: AccountOAuthPerms): string[] {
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
