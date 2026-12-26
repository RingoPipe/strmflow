import { describe, expect, it } from 'vitest';
import type { AccountDriveRole, GoogleAccount } from '../../../../types/accounts';
import {
  buildDriveRoleMap,
  buildEditReauthDraft,
  buildSaveAccountPayload,
  createInitialEditingAccountState,
  getDriveRoleActionLabel,
  hasOAuthPermsChanged,
  isEditModalBusy,
  parseQpsLimit,
  resolveDefaultRoleAdminId,
} from './editAccountHelpers';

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

describe('editAccountHelpers', () => {
  describe('resolveDefaultRoleAdminId', () => {
    it('prefers a different rwAdminAccount over self', () => {
      const self = makeAccount({ id: 'acc-1', read_only_lock: false });
      const otherRw = makeAccount({ id: 'acc-2', read_only_lock: false });
      expect(resolveDefaultRoleAdminId('acc-1', [self, otherRw], [self, otherRw])).toBe('acc-2');
    });

    it('falls back to self rwAdminAccount, then other oauthAccount, then self oauthAccount, then empty', () => {
      const self = makeAccount({ id: 'acc-1', read_only_lock: false });
      const roOther = makeAccount({ id: 'acc-2', read_only_lock: true });
      expect(resolveDefaultRoleAdminId('acc-1', [self], [self, roOther])).toBe('acc-1');
      expect(resolveDefaultRoleAdminId('acc-1', [], [self, roOther])).toBe('acc-2');
      expect(resolveDefaultRoleAdminId('acc-1', [], [self])).toBe('acc-1');
      expect(resolveDefaultRoleAdminId('acc-1', [], [])).toBe('');
    });
  });

  describe('createInitialEditingAccountState', () => {
    it('populates OAuth state and parses scopes correctly', () => {
      const acc = makeAccount({
        oauth_scopes:
          'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform',
        read_only_lock: false,
        qps_limit: 12.5,
      });
      const state = createInitialEditingAccountState(acc, 'admin-1', 'https://app.example.com');
      expect(state.id).toBe('acc-1');
      expect(state.auth_type).toBe('oauth');
      expect(state.qps_limit).toBe('12.5');
      expect(state.driveScope).toBe('readwrite');
      expect(state.origDriveScope).toBe('readwrite');
      expect(state.gcpSaBuilder).toBe(true);
      expect(state.orgGroupAdmin).toBe(false);
      expect(state.reauthRedirectUri).toBe('https://app.example.com/api/oauth/callback');
      expect(state.roleAdminId).toBe('admin-1');
      expect(state.roleTarget).toBe('reader');
      expect(state.client_id).toBe('');
      expect(state.client_secret).toBe('');
      expect(state.refresh_token).toBe('');
    });

    it('defaults missing auth_type to oauth and handles disabled / null qps', () => {
      const acc = makeAccount({
        auth_type: undefined,
        enabled: false,
        qps_limit: null,
        email: '',
      });
      const state = createInitialEditingAccountState(acc, '', 'http://localhost:8080');
      expect(state.auth_type).toBe('oauth');
      expect(state.enabled).toBe(false);
      expect(state.qps_limit).toBe('');
      expect(state.email).toBe('');
    });

    it('restores matching reauthSession fields while keeping orig scopes from live account', () => {
      const acc = makeAccount({
        id: 'acc-1',
        oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
      });
      const restored = createInitialEditingAccountState(acc, '', 'https://app.example.com', '', {
        accountId: 'acc-1',
        driveScope: 'readwrite',
        gcpSaBuilder: true,
        orgGroupAdmin: false,
        reauthRedirectUri: 'http://127.0.0.1:53682/',
        reauthUrl: 'https://accounts.google.com/o/oauth2/auth?state=st-1',
        reauthState: 'st-1',
        reauthCallbackInput: '4/raw',
        showAdvancedReauth: true,
      });
      expect(restored.origDriveScope).toBe('readonly');
      expect(restored.driveScope).toBe('readwrite');
      expect(restored.gcpSaBuilder).toBe(true);
      expect(restored.reauthRedirectUri).toBe('http://127.0.0.1:53682/');
      expect(restored.reauthUrl).toBe('https://accounts.google.com/o/oauth2/auth?state=st-1');
      expect(restored.reauthState).toBe('st-1');
      expect(restored.reauthCallbackInput).toBe('4/raw');
      expect(restored.showAdvancedReauth).toBe(true);

      const ignored = createInitialEditingAccountState(acc, '', 'https://app.example.com', '', {
        accountId: 'acc-other',
        driveScope: 'readwrite',
        gcpSaBuilder: true,
        orgGroupAdmin: false,
        reauthRedirectUri: 'http://127.0.0.1:53682/',
        reauthUrl: 'https://accounts.google.com/o/oauth2/auth?state=st-other',
        reauthState: 'st-other',
        reauthCallbackInput: '',
        showAdvancedReauth: true,
      });
      expect(ignored.driveScope).toBe('readonly');
      expect(ignored.reauthState).toBe('');
      expect(ignored.showAdvancedReauth).toBe(false);
    });
  });

  describe('hasOAuthPermsChanged', () => {
    it('returns false when unchanged or when auth_type is service_account', () => {
      const base = createInitialEditingAccountState(makeAccount(), '', 'http://localhost');
      expect(hasOAuthPermsChanged(base)).toBe(false);
      expect(
        hasOAuthPermsChanged({ ...base, auth_type: 'service_account', driveScope: 'readwrite' })
      ).toBe(false);
    });

    it('returns true when any OAuth permission differs from original', () => {
      const base = createInitialEditingAccountState(makeAccount(), '', 'http://localhost');
      expect(hasOAuthPermsChanged({ ...base, driveScope: 'readwrite' })).toBe(true);
      expect(hasOAuthPermsChanged({ ...base, gcpSaBuilder: true })).toBe(true);
      expect(hasOAuthPermsChanged({ ...base, orgGroupAdmin: true })).toBe(true);
    });
  });

  describe('isEditModalBusy', () => {
    it('identifies active busy states', () => {
      expect(isEditModalBusy('')).toBe(false);
      expect(isEditModalBusy('edit')).toBe(true);
      expect(isEditModalBusy('edit_reauth')).toBe(true);
      expect(isEditModalBusy('edit_exchange')).toBe(true);
      expect(isEditModalBusy('edit_drive_roles')).toBe(true);
    });
  });

  describe('parseQpsLimit', () => {
    it('parses positive numbers and returns null for empty, zero, negative, or invalid input', () => {
      expect(parseQpsLimit('10')).toBe(10);
      expect(parseQpsLimit(' 3.5 ')).toBe(3.5);
      expect(parseQpsLimit('')).toBeNull();
      expect(parseQpsLimit('   ')).toBeNull();
      expect(parseQpsLimit('0')).toBeNull();
      expect(parseQpsLimit('-2')).toBeNull();
      expect(parseQpsLimit('abc')).toBeNull();
      expect(parseQpsLimit('Infinity')).toBeNull();
      expect(parseQpsLimit('-Infinity')).toBeNull();
      expect(parseQpsLimit('NaN')).toBeNull();
    });
  });

  describe('buildSaveAccountPayload', () => {
    it('omits read_only_lock when untouched on existing account and includes it when toggled', () => {
      const state = createInitialEditingAccountState(makeAccount(), '', 'http://localhost');
      state.name = '更新后名称';
      state.qps_limit = '8.5';
      state.client_id = 'new-cid';
      state.enabled = false;
      expect(buildSaveAccountPayload(state)).toEqual({
        id: 'acc-1',
        name: '更新后名称',
        auth_type: 'oauth',
        client_id: 'new-cid',
        client_secret: '',
        refresh_token: '',
        sa_private_key: '',
        qps_limit: 8.5,
        enabled: false,
      });

      state.read_only_lock = false;
      state.readOnlyLockTouched = true;
      expect(buildSaveAccountPayload(state)).toEqual({
        id: 'acc-1',
        name: '更新后名称',
        auth_type: 'oauth',
        client_id: 'new-cid',
        client_secret: '',
        refresh_token: '',
        sa_private_key: '',
        qps_limit: 8.5,
        enabled: false,
        read_only_lock: false,
      });
    });
  });

  describe('buildEditReauthDraft', () => {
    it('builds draft with trimmed fields, fallback redirect URI, and computed scopes', () => {
      const state = createInitialEditingAccountState(makeAccount(), '', 'https://origin.test');
      state.name = '  我的账号  ';
      state.client_id = ' cid-1 ';
      state.client_secret = ' sec-1 ';
      state.reauthRedirectUri = '   ';
      state.driveScope = 'readwrite';
      state.gcpSaBuilder = true;

      const draft = buildEditReauthDraft(state, 'https://origin.test');
      expect(draft).toEqual({
        account_remark: '我的账号',
        target_account_id: 'acc-1',
        reuse_account_id: 'acc-1',
        client_id: 'cid-1',
        client_secret: 'sec-1',
        redirect_uri: 'https://origin.test/api/oauth/callback',
        scope_mode: 'full_admin_all',
        custom_scopes: [
          'https://www.googleapis.com/auth/drive',
          'https://www.googleapis.com/auth/cloud-platform',
        ],
      });
    });
  });

  describe('buildDriveRoleMap', () => {
    it('indexes roles by account_id::drive_id', () => {
      const role: AccountDriveRole = {
        account_id: 'acc-1',
        drive_id: 'drv-1',
        role: 'writer',
        can_read: true,
        can_upload: true,
        can_trash_move: false,
        error: '',
        checked_at: '2026-01-01T00:00:00Z',
      };
      const map = buildDriveRoleMap([role]);
      expect(map.get('acc-1::drv-1')).toEqual(role);
      expect(map.get('acc-1::drv-2')).toBeUndefined();
    });
  });

  describe('getDriveRoleActionLabel', () => {
    it('returns localized labels for known actions and fallback for unknown', () => {
      expect(getDriveRoleActionLabel('created')).toBe('已直加');
      expect(getDriveRoleActionLabel('updated')).toBe('已更新');
      expect(getDriveRoleActionLabel('unchanged')).toBe('已是目标角色');
      expect(getDriveRoleActionLabel('removed')).toBe('已移除直加');
      expect(getDriveRoleActionLabel('not_direct')).toBe('无直加记录');
      expect(getDriveRoleActionLabel('error')).toBe('失败');
      expect(getDriveRoleActionLabel('unexpected')).toBe('失败');
    });
  });
});
