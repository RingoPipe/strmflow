import { describe, expect, it } from 'vitest';
import type { SaAuthFormValue } from '../../SaAuthModeConfigurator';
import {
  buildPoolGrantPayload,
  getPoolGrantFieldErrors,
  getPoolGrantValidationToast,
} from './poolGrantHelpers';

function makeForm(overrides: Partial<SaAuthFormValue> = {}): SaAuthFormValue {
  return {
    authMode: 'direct_sa',
    orgGroupAccountId: '',
    groupEmail: '',
    driveAdminAccountId: 'acc-drive-admin',
    driveRole: 'reader',
    selectedDriveIds: ['drv-1'],
    ...overrides,
  };
}

describe('poolGrantHelpers', () => {
  it('validates direct_sa required fields and toast priority', () => {
    const missingAdmin = makeForm({ driveAdminAccountId: '', selectedDriveIds: [] });
    expect(getPoolGrantFieldErrors(missingAdmin)).toEqual({
      driveAdminAccountId: '直加 SA 模式请选择共享盘管理员 OAuth 账号',
      selectedDriveIds: '请至少勾选 1 个目标共享盘',
      orgGroupAccountId: undefined,
      groupEmail: undefined,
    });
    expect(getPoolGrantValidationToast(missingAdmin)).toBe(
      '直加 SA 模式请选择共享盘管理员 OAuth 账号'
    );

    const missingDrives = makeForm({ selectedDriveIds: [] });
    expect(getPoolGrantValidationToast(missingDrives)).toBe('请至少勾选 1 个目标共享盘');

    const validDirect = makeForm();
    expect(getPoolGrantValidationToast(validDirect)).toBeNull();
  });

  it('validates org_group required fields and builds trimmed payloads', () => {
    const missingOrg = makeForm({
      authMode: 'org_group',
      orgGroupAccountId: '',
      groupEmail: '   ',
    });
    expect(getPoolGrantFieldErrors(missingOrg)).toEqual({
      driveAdminAccountId: undefined,
      selectedDriveIds: undefined,
      orgGroupAccountId: '请选择域名群组管理员 OAuth 账号',
      groupEmail: '请填写组织群组邮箱',
    });
    expect(getPoolGrantValidationToast(missingOrg)).toBe(
      '域名组织群组模式请选择域名群组管理员并填写群组邮箱'
    );

    const orgPayload = buildPoolGrantPayload(
      'pool-1',
      makeForm({
        authMode: 'org_group',
        orgGroupAccountId: 'acc-org',
        groupEmail: ' team@example.com ',
        driveAdminAccountId: '',
        selectedDriveIds: ['drv-1'],
      })
    );
    expect(orgPayload).toEqual({
      generate_sas: false,
      pool_id: 'pool-1',
      auth_mode: 'org_group',
      org_group_account_id: 'acc-org',
      group_email: 'team@example.com',
      create_group_if_missing: true,
      drive_admin_account_id: '',
      drive_ids: [],
      drive_role: 'reader',
      grant_group_to_drives: false,
    });

    const freePayload = buildPoolGrantPayload(
      'pool-2',
      makeForm({
        authMode: 'free_group',
        orgGroupAccountId: 'ignored-org',
        groupEmail: 'group@googlegroups.com',
        driveAdminAccountId: 'acc-drive',
        driveRole: 'fileOrganizer',
        selectedDriveIds: ['drv-a', 'drv-b'],
      })
    );
    expect(freePayload).toEqual({
      generate_sas: false,
      pool_id: 'pool-2',
      auth_mode: 'free_group',
      org_group_account_id: '',
      group_email: 'group@googlegroups.com',
      create_group_if_missing: true,
      drive_admin_account_id: 'acc-drive',
      drive_ids: ['drv-a', 'drv-b'],
      drive_role: 'fileOrganizer',
      grant_group_to_drives: true,
    });
  });
});
