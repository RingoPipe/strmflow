import type { GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';

export function isOAuthAccount(acc: GoogleAccount): boolean {
  return (acc.auth_type || 'oauth') === 'oauth';
}

export function isServiceAccount(acc: GoogleAccount): boolean {
  return acc.auth_type === 'service_account';
}

export function hasGcpScope(acc: GoogleAccount): boolean {
  return (acc.oauth_scopes || '').toLowerCase().includes('cloud-platform');
}

export function hasOrgGroupScope(acc: GoogleAccount): boolean {
  const sc = (acc.oauth_scopes || '').toLowerCase();
  return sc.includes('admin.directory.group') || sc.includes('cloud-identity.groups');
}

export function hasDriveWriteScope(acc: GoogleAccount): boolean {
  const sc = (acc.oauth_scopes || '').toLowerCase();
  return (
    (sc.includes('/auth/drive') && !sc.includes('drive.readonly')) || (!sc && !acc.read_only_lock)
  );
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
  const raw = (acc.oauth_scopes || '').toLowerCase();
  const tags: string[] = [];
  if (hasGcpScope(acc)) tags.push('GCP建号');
  if (hasOrgGroupScope(acc)) tags.push('组织群组');
  if (raw.includes('/auth/drive') && !raw.includes('drive.readonly')) tags.push('Drive读写');
  else if (raw.includes('drive.readonly')) tags.push('Drive只读');
  return tags;
}
