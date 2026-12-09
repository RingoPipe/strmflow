import { describe, expect, it } from 'vitest';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
} from '../components/accounts/oauthScopeHelpers';
import { makeAccount } from '../test/fixtures';

describe('parseAccountOAuthPerms', () => {
  it('detects readwrite, readonly, gcpSaBuilder, and orgGroupAdmin scopes', () => {
    const rwFull = makeAccount({
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
    });
    expect(parseAccountOAuthPerms(rwFull)).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: true,
      orgGroupAdmin: true,
    });

    const roOnly = makeAccount({
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    });
    expect(parseAccountOAuthPerms(roOnly)).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });

    const gcpOnly = makeAccount({
      oauth_scopes:
        'https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/cloud-identity.groups',
    });
    expect(parseAccountOAuthPerms(gcpOnly)).toEqual({
      driveScope: 'none',
      gcpSaBuilder: true,
      orgGroupAdmin: true,
    });
  });

  it('infers Drive scope from read_only_lock for legacy accounts with empty oauth_scopes', () => {
    expect(parseAccountOAuthPerms(makeAccount({ oauth_scopes: '', read_only_lock: true }))).toEqual(
      {
        driveScope: 'readonly',
        gcpSaBuilder: false,
        orgGroupAdmin: false,
      }
    );

    expect(
      parseAccountOAuthPerms(makeAccount({ oauth_scopes: '   ', read_only_lock: false }))
    ).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });
  });
});

describe('buildCustomOAuthScopes', () => {
  it('builds minimal and combined scope arrays matching selected permissions', () => {
    expect(
      buildCustomOAuthScopes({ driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toEqual([]);

    expect(
      buildCustomOAuthScopes({ driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toEqual(['https://www.googleapis.com/auth/drive.readonly']);

    expect(
      buildCustomOAuthScopes({ driveScope: 'readwrite', gcpSaBuilder: true, orgGroupAdmin: true })
    ).toEqual([
      'https://www.googleapis.com/auth/drive',
      'https://www.googleapis.com/auth/cloud-platform',
      'https://www.googleapis.com/auth/admin.directory.group',
      'https://www.googleapis.com/auth/apps.groups.settings',
      'https://www.googleapis.com/auth/cloud-identity.groups',
    ]);
  });
});
