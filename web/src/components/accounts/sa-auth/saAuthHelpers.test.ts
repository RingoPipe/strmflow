import { describe, expect, it } from 'vitest';
import { makeAccount } from '../../../test/fixtures';
import type { DriveAdminCheckItem } from '../../../types/accounts';
import {
  POOL_MODAL_AUTH_MODES,
  POOL_MODAL_DRIVE_ROLE_OPTIONS,
  WIZARD_AUTH_MODES,
  WIZARD_DRIVE_ROLE_OPTIONS,
  buildDriveCheckMap,
  buildDriveCheckPayload,
  buildSaAuthPayload,
  formatFreeGroupDriveLabel,
  formatOAuthAccountOptionLabel,
  getDriveCheckBadgeTone,
  parseFreeGroupEmail,
  toggleDriveSelection,
  validateDriveCheckAccount,
  validateOrgGroupLoadAccount,
  validateSaAuthConfig,
} from './saAuthHelpers';

function makeDriveCheck(overrides: Partial<DriveAdminCheckItem> = {}): DriveAdminCheckItem {
  return {
    drive_id: 'drv-1',
    drive_name: 'Team Media',
    can_manage_members: true,
    domain_users_only: false,
    total_members: 120,
    group_members: 2,
    direct_sa_members: 10,
    remaining_slots: 480,
    already_present_count: 0,
    error: '',
    ...overrides,
  };
}

describe('saAuthHelpers', () => {
  it('defines expected mode and drive role options for pool_modal and wizard variants', () => {
    expect(POOL_MODAL_AUTH_MODES.map((m) => m.key)).toEqual([
      'org_group',
      'free_group',
      'direct_sa',
    ]);
    expect(WIZARD_AUTH_MODES.map((m) => m.key)).toEqual([
      'org_group',
      'free_group',
      'direct_sa',
      'generate_only',
    ]);
    expect(POOL_MODAL_DRIVE_ROLE_OPTIONS.map((r) => r.key)).toEqual([
      'reader',
      'fileOrganizer',
      'contributor',
    ]);
    expect(WIZARD_DRIVE_ROLE_OPTIONS.map((r) => r.key)).toEqual([
      'reader',
      'fileOrganizer',
      'contributor',
    ]);
  });

  describe('parseFreeGroupEmail', () => {
    it('detects valid @googlegroups.com emails case-insensitively and encodes slug', () => {
      const parsed = parseFreeGroupEmail('  My.Pool+Group@GoogleGroups.COM  ');
      expect(parsed).toEqual({
        trimmed: 'My.Pool+Group@GoogleGroups.COM',
        isFreeGroupEmail: true,
        slug: 'My.Pool+Group',
        manageUrl: 'https://groups.google.com/g/My.Pool%2BGroup/members',
      });
    });

    it('falls back to my-groups URL for empty, non-googlegroups, or missing-local-part emails', () => {
      expect(parseFreeGroupEmail('')).toEqual({
        trimmed: '',
        isFreeGroupEmail: false,
        slug: '',
        manageUrl: 'https://groups.google.com/my-groups',
      });
      expect(parseFreeGroupEmail('@googlegroups.com').isFreeGroupEmail).toBe(false);
      expect(parseFreeGroupEmail('sa@custom-domain.com')).toEqual({
        trimmed: 'sa@custom-domain.com',
        isFreeGroupEmail: false,
        slug: '',
        manageUrl: 'https://groups.google.com/my-groups',
      });
    });
  });

  describe('formatFreeGroupDriveLabel', () => {
    it('formats empty, 1-2 drives, and >2 drives concisely', () => {
      expect(formatFreeGroupDriveLabel([])).toBe('历史使用');
      expect(formatFreeGroupDriveLabel(['Movies'])).toBe('已在 Movies');
      expect(formatFreeGroupDriveLabel(['Movies', 'TV'])).toBe('已在 Movies、TV');
      expect(formatFreeGroupDriveLabel(['Movies', 'TV', 'Anime'])).toBe('已在 Movies、TV 等 3 盘');
    });
  });

  describe('formatOAuthAccountOptionLabel', () => {
    it('omits scope tags when includeScopeTags is false and appends tags when enabled', () => {
      const acc = makeAccount({
        id: 'acc-1',
        name: 'Workspace Admin',
        email: 'admin@example.com',
        oauth_scopes:
          'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/admin.directory.group',
      });

      expect(formatOAuthAccountOptionLabel(acc, false)).toBe('Workspace Admin (admin@example.com)');
      const withTags = formatOAuthAccountOptionLabel(acc, true);
      expect(withTags).toContain('Workspace Admin (admin@example.com)');
      expect(withTags).toMatch(/\[.+\]/);
    });

    it('does not append empty brackets when account has no recognized scope tags', () => {
      const acc = makeAccount({
        id: 'acc-2',
        name: 'Basic OAuth',
        email: 'basic@example.com',
        oauth_scopes: '',
      });
      expect(formatOAuthAccountOptionLabel(acc, true)).toBe('Basic OAuth (basic@example.com)');
    });
  });

  describe('toggleDriveSelection', () => {
    it('adds missing drive IDs and removes existing drive IDs without mutating input', () => {
      const initial = ['drv-1', 'drv-2'];
      expect(toggleDriveSelection(initial, 'drv-3')).toEqual(['drv-1', 'drv-2', 'drv-3']);
      expect(toggleDriveSelection(initial, 'drv-1')).toEqual(['drv-2']);
      expect(initial).toEqual(['drv-1', 'drv-2']);
    });
  });

  describe('drive check helpers', () => {
    it('indexes checks by drive_id', () => {
      const checks = [makeDriveCheck({ drive_id: 'drv-a' }), makeDriveCheck({ drive_id: 'drv-b' })];
      const map = buildDriveCheckMap(checks);
      expect(map.size).toBe(2);
      expect(map.get('drv-a')?.drive_id).toBe('drv-a');
      expect(map.get('drv-b')?.drive_id).toBe('drv-b');
    });

    it('classifies badge tone across error, non-admin, warning (>550), and ok (<=550)', () => {
      expect(getDriveCheckBadgeTone(makeDriveCheck({ error: '403' }))).toBe('error');
      expect(getDriveCheckBadgeTone(makeDriveCheck({ can_manage_members: false }))).toBe('error');
      expect(getDriveCheckBadgeTone(makeDriveCheck({ total_members: 551 }))).toBe('warning');
      expect(getDriveCheckBadgeTone(makeDriveCheck({ total_members: 550 }))).toBe('ok');
    });

    it('validates account presence for org group load and drive pre-check', () => {
      expect(validateOrgGroupLoadAccount('')).toBe('请先选择域名群组管理员账号');
      expect(validateOrgGroupLoadAccount('acc-org')).toBeNull();
      expect(validateDriveCheckAccount('')).toBe('请先选择共享盘管理员 OAuth 账号后再执行水位预检');
      expect(validateDriveCheckAccount('acc-drive')).toBeNull();
    });

    it('builds drive pre-check payload with undefined for empty drive_ids or pool_id', () => {
      expect(
        buildDriveCheckPayload({
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1', 'drv-2'],
          checkPoolId: 'pool-1',
        })
      ).toEqual({
        drive_admin_account_id: 'acc-drive',
        drive_ids: ['drv-1', 'drv-2'],
        pool_id: 'pool-1',
      });

      expect(
        buildDriveCheckPayload({
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: [],
          checkPoolId: '',
        })
      ).toEqual({
        drive_admin_account_id: 'acc-drive',
        drive_ids: undefined,
        pool_id: undefined,
      });
    });
  });

  describe('validateSaAuthConfig', () => {
    it('validates org_group requirements', () => {
      expect(
        validateSaAuthConfig({
          authMode: 'org_group',
          orgGroupAccountId: '',
          groupEmail: 'sa@example.com',
          driveAdminAccountId: '',
          selectedDriveIds: [],
        })
      ).toBe('域名组织群组模式请选择域名群组管理员 OAuth 账号');

      expect(
        validateSaAuthConfig({
          authMode: 'org_group',
          orgGroupAccountId: 'acc-org',
          groupEmail: '   ',
          driveAdminAccountId: '',
          selectedDriveIds: [],
        })
      ).toBe('请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）');

      expect(
        validateSaAuthConfig({
          authMode: 'org_group',
          orgGroupAccountId: 'acc-org',
          groupEmail: 'sa@example.com',
          driveAdminAccountId: '',
          selectedDriveIds: [],
        })
      ).toBeNull();
    });

    it('validates direct_sa requirements', () => {
      expect(
        validateSaAuthConfig({
          authMode: 'direct_sa',
          orgGroupAccountId: '',
          groupEmail: '',
          driveAdminAccountId: '',
          selectedDriveIds: ['drv-1'],
        })
      ).toBe('管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号');

      expect(
        validateSaAuthConfig({
          authMode: 'direct_sa',
          orgGroupAccountId: '',
          groupEmail: '',
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: [],
        })
      ).toBe('请至少勾选 1 个目标共享盘');

      expect(
        validateSaAuthConfig({
          authMode: 'direct_sa',
          orgGroupAccountId: '',
          groupEmail: '',
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
        })
      ).toBeNull();
    });

    it('allows free_group and generate_only without required fields', () => {
      expect(
        validateSaAuthConfig({
          authMode: 'free_group',
          orgGroupAccountId: '',
          groupEmail: '',
          driveAdminAccountId: '',
          selectedDriveIds: [],
        })
      ).toBeNull();

      expect(
        validateSaAuthConfig({
          authMode: 'generate_only',
          orgGroupAccountId: '',
          groupEmail: '',
          driveAdminAccountId: '',
          selectedDriveIds: [],
        })
      ).toBeNull();
    });
  });

  describe('buildSaAuthPayload', () => {
    it('builds trimmed org_group payload with drive grants when drive admin and drives are set', () => {
      expect(
        buildSaAuthPayload({
          authMode: 'org_group',
          orgGroupAccountId: 'acc-org',
          groupEmail: '  pool@example.com  ',
          groupName: '  Pool Group  ',
          createGroupIfMissing: false,
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
          driveRole: 'fileOrganizer',
        })
      ).toEqual({
        auth_mode: 'org_group',
        org_group_account_id: 'acc-org',
        group_email: 'pool@example.com',
        group_name: 'Pool Group',
        create_group_if_missing: false,
        drive_admin_account_id: 'acc-drive',
        drive_ids: ['drv-1'],
        drive_role: 'fileOrganizer',
        grant_group_to_drives: true,
      });
    });

    it('clears org/group fields in direct_sa and clears drive fields in generate_only', () => {
      expect(
        buildSaAuthPayload({
          authMode: 'direct_sa',
          orgGroupAccountId: 'acc-org',
          groupEmail: 'ignored@example.com',
          groupName: 'Ignored',
          createGroupIfMissing: true,
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
          driveRole: 'reader',
        })
      ).toEqual({
        auth_mode: 'direct_sa',
        org_group_account_id: '',
        group_email: '',
        group_name: '',
        create_group_if_missing: false,
        drive_admin_account_id: 'acc-drive',
        drive_ids: ['drv-1'],
        drive_role: 'reader',
        grant_group_to_drives: true,
      });

      expect(
        buildSaAuthPayload({
          authMode: 'generate_only',
          orgGroupAccountId: 'acc-org',
          groupEmail: 'ignored@googlegroups.com',
          groupName: 'Ignored',
          createGroupIfMissing: true,
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
          driveRole: 'contributor',
        })
      ).toEqual({
        auth_mode: 'generate_only',
        org_group_account_id: '',
        group_email: '',
        group_name: '',
        create_group_if_missing: false,
        drive_admin_account_id: '',
        drive_ids: [],
        drive_role: 'contributor',
        grant_group_to_drives: false,
      });
    });

    it('omits drive_ids when driveAdminAccountId is empty in free_group mode', () => {
      const payload = buildSaAuthPayload({
        authMode: 'free_group',
        orgGroupAccountId: 'acc-org',
        groupEmail: '  my-pool@googlegroups.com ',
        driveAdminAccountId: '',
        selectedDriveIds: ['drv-1', 'drv-2'],
        driveRole: 'reader',
      });
      expect(payload.org_group_account_id).toBe('');
      expect(payload.group_email).toBe('my-pool@googlegroups.com');
      expect(payload.drive_ids).toEqual([]);
      expect(payload.grant_group_to_drives).toBe(false);
    });
  });
});
