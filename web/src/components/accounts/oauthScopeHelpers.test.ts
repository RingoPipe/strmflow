import { describe, expect, it } from 'vitest';
import { makeAccount } from '../../test/fixtures';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
  permsToScopeMode,
  scopeModeToOAuthPerms,
} from './oauthScopeHelpers';

describe('oauthScopeHelpers', () => {
  it('parses account OAuth permissions across explicit, mixed-case, and legacy empty scopes', () => {
    expect(
      parseAccountOAuthPerms(
        makeAccount({
          oauth_scopes:
            '  HTTPS://WWW.GOOGLEAPIS.COM/AUTH/DRIVE   https://www.googleapis.com/auth/cloud-platform  ',
          read_only_lock: true,
        })
      )
    ).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: true,
      orgGroupAdmin: false,
    });

    expect(
      parseAccountOAuthPerms(
        makeAccount({
          oauth_scopes:
            'https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/cloud-identity.groups',
          read_only_lock: false,
        })
      )
    ).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: true,
    });

    // Legacy accounts without stored scopes infer from read_only_lock
    expect(
      parseAccountOAuthPerms(makeAccount({ oauth_scopes: '   ', read_only_lock: true }))
    ).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });
    expect(
      parseAccountOAuthPerms(makeAccount({ oauth_scopes: '', read_only_lock: false }))
    ).toEqual({
      driveScope: 'readwrite',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });

    // Non-empty non-drive scopes resolve to driveScope 'none'
    expect(
      parseAccountOAuthPerms(
        makeAccount({
          oauth_scopes: 'https://www.googleapis.com/auth/admin.directory.group',
          read_only_lock: false,
        })
      )
    ).toEqual({
      driveScope: 'none',
      gcpSaBuilder: false,
      orgGroupAdmin: true,
    });
  });

  it('builds custom OAuth scope arrays for each permission combination', () => {
    expect(
      buildCustomOAuthScopes({
        driveScope: 'none',
        gcpSaBuilder: false,
        orgGroupAdmin: false,
      })
    ).toEqual([]);

    expect(
      buildCustomOAuthScopes({
        driveScope: 'readonly',
        gcpSaBuilder: true,
        orgGroupAdmin: false,
      })
    ).toEqual([
      'https://www.googleapis.com/auth/drive.readonly',
      'https://www.googleapis.com/auth/cloud-platform',
    ]);

    expect(
      buildCustomOAuthScopes({
        driveScope: 'readwrite',
        gcpSaBuilder: true,
        orgGroupAdmin: true,
      })
    ).toEqual([
      'https://www.googleapis.com/auth/drive',
      'https://www.googleapis.com/auth/cloud-platform',
      'https://www.googleapis.com/auth/admin.directory.group',
      'https://www.googleapis.com/auth/apps.groups.settings',
      'https://www.googleapis.com/auth/cloud-identity.groups',
    ]);
  });

  it('maps between scopeMode strings and OAuthPermSelection objects', () => {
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
    expect(scopeModeToOAuthPerms('unknown_mode')).toEqual({
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    });

    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toBe('readwrite');
    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: true, orgGroupAdmin: false })
    ).toBe('full_admin_all');
    expect(
      permsToScopeMode({ driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: true })
    ).toBe('full_admin_all');
    expect(
      permsToScopeMode({ driveScope: 'readonly', gcpSaBuilder: true, orgGroupAdmin: true })
    ).toBe('gcp_sa_builder');
    expect(permsToScopeMode({ driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: true })).toBe(
      'org_group_admin'
    );
    expect(
      permsToScopeMode({ driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false })
    ).toBe('readonly');
  });
});
