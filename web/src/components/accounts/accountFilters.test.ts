import { describe, expect, it } from 'vitest';
import { makeAccount, makeDrive } from '../../test/fixtures';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterRwAdminAccounts,
  filterServiceAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
  getAccountScopeTags,
  hasDriveWriteScope,
  hasGcpScope,
  hasOrgGroupScope,
  isOAuthAccount,
  isServiceAccount,
} from './accountFilters';

describe('accountFilters', () => {
  it('distinguishes OAuth accounts (including empty auth_type fallback) from service accounts', () => {
    const oauth = makeAccount({ id: 'a1', auth_type: 'oauth' });
    const legacy = makeAccount({ id: 'a2', auth_type: '' as 'oauth' });
    const sa = makeAccount({ id: 's1', auth_type: 'service_account' });

    expect(isOAuthAccount(oauth)).toBe(true);
    expect(isOAuthAccount(legacy)).toBe(true);
    expect(isOAuthAccount(sa)).toBe(false);

    expect(isServiceAccount(oauth)).toBe(false);
    expect(isServiceAccount(legacy)).toBe(false);
    expect(isServiceAccount(sa)).toBe(true);

    expect(filterOAuthAccounts([oauth, legacy, sa]).map((a) => a.id)).toEqual(['a1', 'a2']);
    expect(filterServiceAccounts([oauth, legacy, sa]).map((a) => a.id)).toEqual(['s1']);
  });

  it('detects GCP, org group, and Drive write scopes case-insensitively with legacy fallback', () => {
    const gcpAcc = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/CLOUD-PLATFORM',
    });
    const dirGroupAcc = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/ADMIN.DIRECTORY.GROUP',
    });
    const ciGroupAcc = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/cloud-identity.groups',
    });
    const driveRw = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
      read_only_lock: true,
    });
    const driveRo = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
      read_only_lock: false,
    });
    const legacyWritable = makeAccount({
      oauth_scopes: '',
      read_only_lock: false,
    });
    const legacyLocked = makeAccount({
      oauth_scopes: '',
      read_only_lock: true,
    });

    expect(hasGcpScope(gcpAcc)).toBe(true);
    expect(hasGcpScope(driveRo)).toBe(false);

    expect(hasOrgGroupScope(dirGroupAcc)).toBe(true);
    expect(hasOrgGroupScope(ciGroupAcc)).toBe(true);
    expect(hasOrgGroupScope(gcpAcc)).toBe(false);

    expect(hasDriveWriteScope(driveRw)).toBe(true);
    expect(hasDriveWriteScope(driveRo)).toBe(false);
    expect(hasDriveWriteScope(legacyWritable)).toBe(true);
    expect(hasDriveWriteScope(legacyLocked)).toBe(false);
  });

  it('filters GCP-capable, org-group, and enabled read-write admin OAuth accounts', () => {
    const gcpOauth = makeAccount({
      id: 'oauth-gcp',
      auth_type: 'oauth',
      oauth_scopes: 'https://www.googleapis.com/auth/cloud-platform',
      enabled: true,
      read_only_lock: false,
    });
    const orgOauth = makeAccount({
      id: 'oauth-org',
      auth_type: 'oauth',
      oauth_scopes: 'https://www.googleapis.com/auth/cloud-identity.groups',
      enabled: false,
      read_only_lock: false,
    });
    const lockedOauth = makeAccount({
      id: 'oauth-locked',
      auth_type: 'oauth',
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
      enabled: true,
      read_only_lock: true,
    });
    const saWithScopes = makeAccount({
      id: 'sa-1',
      auth_type: 'service_account',
      oauth_scopes:
        'https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
      enabled: true,
      read_only_lock: false,
    });

    const accounts = [gcpOauth, orgOauth, lockedOauth, saWithScopes];
    expect(filterGcpCapableAccounts(accounts).map((a) => a.id)).toEqual(['oauth-gcp']);
    expect(filterOrgGroupAccounts(accounts).map((a) => a.id)).toEqual(['oauth-org']);
    expect(filterRwAdminAccounts(accounts).map((a) => a.id)).toEqual(['oauth-gcp']);
  });

  it('finds the best default Drive admin account with fallback to unlocked OAuth', () => {
    const sa = makeAccount({
      id: 'sa-1',
      auth_type: 'service_account',
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
    });
    const roUnlocked = makeAccount({
      id: 'oauth-ro-unlocked',
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
      read_only_lock: false,
    });
    const rwAccount = makeAccount({
      id: 'oauth-rw',
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
      read_only_lock: true,
    });
    const roLocked = makeAccount({
      id: 'oauth-ro-locked',
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
      read_only_lock: true,
    });

    expect(findDefaultDriveAdminAccount([sa, roUnlocked, rwAccount])?.id).toBe('oauth-rw');
    expect(findDefaultDriveAdminAccount([sa, roLocked, roUnlocked])?.id).toBe('oauth-ro-unlocked');
    expect(findDefaultDriveAdminAccount([sa, roLocked])).toBeUndefined();
  });

  it('filters shared drives with optional root exclusion and formats scope tags', () => {
    const drives = [
      makeDrive({ drive_id: 'td-1', is_team_drive: true }),
      makeDrive({ drive_id: 'root', is_team_drive: true }),
      makeDrive({ drive_id: 'personal-1', is_team_drive: false }),
    ];

    expect(filterSharedDrives(drives).map((d) => d.drive_id)).toEqual(['td-1', 'root']);
    expect(filterSharedDrives(drives, true).map((d) => d.drive_id)).toEqual(['td-1']);

    const fullAcc = makeAccount({
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
    });
    const roAcc = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    });
    const emptyAcc = makeAccount({ oauth_scopes: '' });

    expect(getAccountScopeTags(fullAcc)).toEqual(['GCP建号', '组织群组', 'Drive读写']);
    expect(getAccountScopeTags(roAcc)).toEqual(['Drive只读']);
    expect(getAccountScopeTags(emptyAcc)).toEqual([]);
  });

  it('uses exact token matching so partial or readonly scope suffixes do not misclassify accounts', () => {
    const combinedDrive = makeAccount({
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/drive.readonly',
      read_only_lock: true,
    });
    const metadataOnly = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/drive.metadata.readonly',
      read_only_lock: false,
    });
    const gcpReadonly = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/cloud-platform.read-only',
    });
    const orgReadonly = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/admin.directory.group.readonly',
    });

    expect(hasDriveWriteScope(combinedDrive)).toBe(true);
    expect(getAccountScopeTags(combinedDrive)).toEqual(['Drive读写']);

    expect(hasDriveWriteScope(metadataOnly)).toBe(false);
    expect(getAccountScopeTags(metadataOnly)).toEqual([]);

    expect(hasGcpScope(gcpReadonly)).toBe(false);
    expect(hasOrgGroupScope(orgReadonly)).toBe(false);
  });
});
