import { describe, expect, it } from 'vitest';
import type { GoogleAccount } from '../../../../types/accounts';
import { createInitialEditingAccountState } from './editAccountHelpers';
import {
  computeEditAccountDirty,
  hasReauthSessionPatchKeys,
  isLiveReauthCompleted,
  normalizeEditingAccountPatch,
  reconcileLiveAccountState,
  toLiveAccountSnapshot,
  toReauthSession,
} from './editAccountStateHelpers';

function makeAccount(overrides: Partial<GoogleAccount> = {}): GoogleAccount {
  return {
    id: 'acc-1',
    name: '主账号',
    email: 'main@example.com',
    auth_type: 'oauth',
    client_id: 'cid',
    client_secret: 'csec',
    refresh_token: 'rtok',
    oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    qps_limit: 5,
    enabled: true,
    read_only_lock: true,
    created_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

describe('editAccountStateHelpers', () => {
  it('projects reauth session and detects reauth session patch keys', () => {
    const state = createInitialEditingAccountState(makeAccount(), '', 'https://app.test');
    state.reauthUrl = 'https://accounts.google.com/o/oauth2/auth';
    state.reauthState = 'st-1';

    expect(toReauthSession(state)).toEqual({
      accountId: 'acc-1',
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
      reauthRedirectUri: 'https://app.test/api/oauth/callback',
      reauthUrl: 'https://accounts.google.com/o/oauth2/auth',
      reauthState: 'st-1',
      reauthCallbackInput: '',
      showAdvancedReauth: false,
    });
    expect(hasReauthSessionPatchKeys({ name: 'x' })).toBe(false);
    expect(hasReauthSessionPatchKeys({ reauthCallbackInput: 'code' })).toBe(true);
  });

  it('normalizes read_only_lock touch flag and clears reauthState when clearing reauthUrl', () => {
    expect(normalizeEditingAccountPatch({ read_only_lock: false })).toEqual({
      read_only_lock: false,
      readOnlyLockTouched: true,
    });
    expect(
      normalizeEditingAccountPatch({ read_only_lock: false, readOnlyLockTouched: false })
    ).toEqual({
      read_only_lock: false,
      readOnlyLockTouched: false,
    });
    expect(normalizeEditingAccountPatch({ reauthUrl: '' })).toEqual({
      reauthUrl: '',
      reauthState: '',
    });
  });

  it('reconciles live account updates while preserving unsaved local scope edits and lock overrides', () => {
    const initial = makeAccount();
    expect(toLiveAccountSnapshot(initial)).toEqual({
      id: 'acc-1',
      oauth_scopes: initial.oauth_scopes,
      read_only_lock: true,
      email: 'main@example.com',
    });

    const state = createInitialEditingAccountState(initial, '', 'https://app.test');
    state.driveScope = 'readwrite';
    state.reauthUrl = 'https://accounts.google.com/auth';
    state.reauthState = 'st-1';

    const unlocked = makeAccount({
      email: 'updated@example.com',
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
      read_only_lock: false,
    });

    expect(isLiveReauthCompleted(state, unlocked, false)).toBe(false);
    expect(isLiveReauthCompleted(state, unlocked, true)).toBe(true);

    const reconciled = reconcileLiveAccountState(state, {
      account: unlocked,
      scopesChanged: true,
      lockChanged: true,
    });
    expect(reconciled.email).toBe('updated@example.com');
    expect(reconciled.origDriveScope).toBe('readwrite');
    expect(reconciled.driveScope).toBe('readwrite');
    expect(reconciled.reauthUrl).toBe('');
    expect(reconciled.reauthState).toBe('');
    expect(reconciled.read_only_lock).toBe(false);

    const touchedState = {
      ...createInitialEditingAccountState(initial, '', 'https://app.test'),
      gcpSaBuilder: true,
      readOnlyLockTouched: true,
      read_only_lock: true,
    };
    const preserved = reconcileLiveAccountState(touchedState, {
      account: unlocked,
      scopesChanged: true,
      lockChanged: true,
    });
    expect(preserved.origDriveScope).toBe('readwrite');
    expect(preserved.driveScope).toBe('readonly');
    expect(preserved.gcpSaBuilder).toBe(true);
    expect(preserved.read_only_lock).toBe(true);
  });

  it('computes dirty state across credential, reauth, and role selection changes', () => {
    const acc = makeAccount();
    const base = createInitialEditingAccountState(acc, '', 'https://app.test');
    const ctx = {
      defaultRedirectUri: 'https://app.test/api/oauth/callback',
      editPermsChanged: false,
      hasLiftedActiveReauth: false,
    };

    expect(computeEditAccountDirty(base, acc, ctx)).toBe(false);
    expect(computeEditAccountDirty({ ...base, name: '新名称' }, acc, ctx)).toBe(true);
    expect(computeEditAccountDirty({ ...base, reauthCallbackInput: 'code=123' }, acc, ctx)).toBe(
      true
    );
    expect(
      computeEditAccountDirty({ ...base, reauthCallbackInput: 'code=123' }, acc, {
        ...ctx,
        hasLiftedActiveReauth: true,
      })
    ).toBe(false);
    expect(computeEditAccountDirty({ ...base, roleSelectedDriveIds: ['drv-1'] }, acc, ctx)).toBe(
      true
    );
  });
});
