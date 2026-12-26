import { describe, expect, it } from 'vitest';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
  permsToScopeMode,
  scopeModeToOAuthPerms,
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

  it('handles mixed casing, irregular whitespace, precedence of readwrite over readonly, and unknown scopes', () => {
    const mixed = makeAccount({
      oauth_scopes:
        '  HTTPS://WWW.GOOGLEAPIS.COM/AUTH/DRIVE.READONLY\t\nhttps://www.googleapis.com/auth/DRIVE  ',
    });
    expect(parseAccountOAuthPerms(mixed)).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });

    const unknownOnly = makeAccount({
      oauth_scopes: 'openid email profile',
      read_only_lock: false,
    });
    expect(parseAccountOAuthPerms(unknownOnly)).toEqual({
      driveScope: 'none',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });

    const missingScopes = makeAccount({
      oauth_scopes: undefined,
      read_only_lock: true,
    });
    expect(parseAccountOAuthPerms(missingScopes)).toEqual({
      driveScope: 'readonly',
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

  it('round-trips built scope lists through parseAccountOAuthPerms', () => {
    const combinations = [
      { driveScope: 'readonly' as const, gcpSaBuilder: false, orgGroupAdmin: false },
      { driveScope: 'readwrite' as const, gcpSaBuilder: false, orgGroupAdmin: false },
      { driveScope: 'none' as const, gcpSaBuilder: true, orgGroupAdmin: false },
      { driveScope: 'none' as const, gcpSaBuilder: false, orgGroupAdmin: true },
      { driveScope: 'readonly' as const, gcpSaBuilder: true, orgGroupAdmin: true },
      { driveScope: 'readwrite' as const, gcpSaBuilder: true, orgGroupAdmin: true },
    ];

    for (const perms of combinations) {
      const scopes = buildCustomOAuthScopes(perms);
      expect(parseAccountOAuthPerms(makeAccount({ oauth_scopes: scopes.join(' ') }))).toEqual(
        perms
      );
    }
  });
});

describe('scopeModeToOAuthPerms and permsToScopeMode', () => {
  it('maps every known scope_mode and falls back to readonly for unknown modes', () => {
    expect(scopeModeToOAuthPerms('readonly')).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });
    expect(scopeModeToOAuthPerms('readwrite')).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });
    expect(scopeModeToOAuthPerms('gcp_sa_builder')).toEqual({
      driveScope: 'none',
      gcpSaBuilder: true,
      orgGroupAdmin: false,
    });
    expect(scopeModeToOAuthPerms('org_group_admin')).toEqual({
      driveScope: 'none',
      gcpSaBuilder: false,
      orgGroupAdmin: true,
    });
    expect(scopeModeToOAuthPerms('full_admin_all')).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: true,
      orgGroupAdmin: true,
    });
    expect(scopeModeToOAuthPerms('unexpected_mode')).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });
  });

  it('derives the expected scope_mode from OAuth permission combinations', () => {
    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toBe('readwrite');
    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: true, orgGroupAdmin: false })
    ).toBe('full_admin_all');
    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: true })
    ).toBe('full_admin_all');
    expect(permsToScopeMode({ driveScope: 'none', gcpSaBuilder: true, orgGroupAdmin: false })).toBe(
      'gcp_sa_builder'
    );
    expect(permsToScopeMode({ driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: true })).toBe(
      'org_group_admin'
    );
    expect(
      permsToScopeMode({ driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toBe('readonly');
    expect(
      permsToScopeMode({ driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toBe('readonly');
  });
});
