import type { GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';

function getScopeTokens(acc: GoogleAccount): string[] {
  return (acc.oauth_scopes || '')
    .trim()
    .split(/\s+/)
    .map((t) => t.toLowerCase())
    .filter(Boolean);
}

function hasDriveFullToken(tokens: string[]): boolean {
  return tokens.some((t) => t === 'https://www.googleapis.com/auth/drive' || t === '/auth/drive');
}

function hasDriveReadonlyToken(tokens: string[]): boolean {
  return tokens.some(
    (t) => t === 'https://www.googleapis.com/auth/drive.readonly' || t === 'drive.readonly'
  );
}

export function isOAuthAccount(acc: GoogleAccount): boolean {
  return (acc.auth_type || 'oauth') === 'oauth';
}

export function isServiceAccount(acc: GoogleAccount): boolean {
  return acc.auth_type === 'service_account';
}

export function hasGcpScope(acc: GoogleAccount): boolean {
  return getScopeTokens(acc).some(
    (t) => t === 'https://www.googleapis.com/auth/cloud-platform' || t === 'cloud-platform'
  );
}

export function hasOrgGroupScope(acc: GoogleAccount): boolean {
  return getScopeTokens(acc).some(
    (t) =>
      t === 'https://www.googleapis.com/auth/admin.directory.group' ||
      t === 'https://www.googleapis.com/auth/cloud-identity.groups' ||
      t === 'admin.directory.group' ||
      t === 'cloud-identity.groups'
  );
}

export function hasDriveWriteScope(acc: GoogleAccount): boolean {
  const tokens = getScopeTokens(acc);
  return hasDriveFullToken(tokens) || (tokens.length === 0 && !acc.read_only_lock);
}

export function filterOAuthAccounts(accounts: GoogleAccount[]): GoogleAccount[] {
  return accounts.filter(isOAuthAccount);
}

export function filterServiceAccounts(accounts: GoogleAccount[]): GoogleAccount[] {
  return accounts.filter(isServiceAccount);
}

export function filterGcpCapableAccounts(accounts: GoogleAccount[]): GoogleAccount[] {
  return accounts.filter((a) => isOAuthAccount(a) && hasGcpScope(a));
}

export function filterOrgGroupAccounts(accounts: GoogleAccount[]): GoogleAccount[] {
  return accounts.filter((a) => isOAuthAccount(a) && hasOrgGroupScope(a));
}

export function filterRwAdminAccounts(accounts: GoogleAccount[]): GoogleAccount[] {
  return accounts.filter((a) => isOAuthAccount(a) && a.enabled !== false && !a.read_only_lock);
}

export function findDefaultDriveAdminAccount(accounts: GoogleAccount[]): GoogleAccount | undefined {
  const oauth = filterOAuthAccounts(accounts);
  return oauth.find(hasDriveWriteScope) || oauth.find((a) => !a.read_only_lock);
}

export function filterSharedDrives(drives: DriveRecord[], excludeRoot = false): DriveRecord[] {
  return drives.filter((d) => d.is_team_drive && (!excludeRoot || d.drive_id !== 'root'));
}

export function getAccountScopeTags(acc: GoogleAccount): string[] {
  const tokens = getScopeTokens(acc);
  const tags: string[] = [];
  if (hasGcpScope(acc)) tags.push('GCP建号');
  if (hasOrgGroupScope(acc)) tags.push('组织群组');
  if (hasDriveFullToken(tokens)) tags.push('Drive读写');
  else if (hasDriveReadonlyToken(tokens)) tags.push('Drive只读');
  return tags;
}
