import { describe, expect, it } from 'vitest';
import {
  SA_COUNT_PRESETS,
  buildSaProvisionRequest,
  clampSaCount,
  estimateProvisionSeconds,
  formatRunButtonLabel,
  formatSaProvisionReceiptSummary,
  getProjectSaRiskLevel,
  getProjectedProjectSaCount,
  getSaProvisionFieldErrors,
  validateSaProvisionInput,
  type SaProvisionRequestInput,
  type SaProvisionValidationInput,
} from './saProvisionHelpers';

function makeValidGenerateInput(
  overrides: Partial<SaProvisionRequestInput> = {}
): SaProvisionRequestInput {
  return {
    sourceMode: 'generate',
    gcpAccountId: 'acc-gcp',
    createNewProject: false,
    projectId: 'proj-1',
    newProjectName: 'StrmFlow SA Pool',
    saCount: 20,
    saPrefix: 'sf-sa',
    readOnlyLock: true,
    targetPoolId: '',
    newPoolName: 'My Pool',
    existingPoolId: 'pool-existing',
    authMode: 'free_group',
    orgGroupAccountId: 'acc-org',
    groupEmail: 'sa@googlegroups.com',
    groupName: 'StrmFlow SA Pool',
    createGroupIfMissing: true,
    driveAdminAccountId: '',
    selectedDriveIds: ['drv-1', 'drv-2'],
    driveRole: 'reader',
    ...overrides,
  };
}

describe('saProvisionHelpers', () => {
  it('exposes standard SA count presets', () => {
    expect(SA_COUNT_PRESETS).toEqual([10, 15, 20, 25, 30]);
  });

  describe('clampSaCount', () => {
    it('clamps values to [1, 100] and falls back to 1 for falsy or NaN inputs', () => {
      expect(clampSaCount(20)).toBe(20);
      expect(clampSaCount('30')).toBe(30);
      expect(clampSaCount(1)).toBe(1);
      expect(clampSaCount(100)).toBe(100);
      expect(clampSaCount(150)).toBe(100);
      expect(clampSaCount(0)).toBe(1);
      expect(clampSaCount(-5)).toBe(1);
      expect(clampSaCount('')).toBe(1);
      expect(clampSaCount('not-a-number')).toBe(1);
    });
  });

  describe('estimateProvisionSeconds', () => {
    it('rounds up 1.6s per SA', () => {
      expect(estimateProvisionSeconds(1)).toBe(2);
      expect(estimateProvisionSeconds(10)).toBe(16);
      expect(estimateProvisionSeconds(20)).toBe(32);
      expect(estimateProvisionSeconds(25)).toBe(40);
    });
  });

  describe('projected SA count and risk levels', () => {
    it('uses only saCount when creating a new project, otherwise adds existing count', () => {
      expect(getProjectedProjectSaCount(true, 45, 20)).toBe(20);
      expect(getProjectedProjectSaCount(false, 45, 20)).toBe(65);
      expect(getProjectedProjectSaCount(false, 0, 20)).toBe(20);
    });

    it('classifies safe (<=30), medium (31..50), and high (>50) risk levels', () => {
      expect(getProjectSaRiskLevel(0)).toBe('safe');
      expect(getProjectSaRiskLevel(30)).toBe('safe');
      expect(getProjectSaRiskLevel(31)).toBe('medium');
      expect(getProjectSaRiskLevel(50)).toBe('medium');
      expect(getProjectSaRiskLevel(51)).toBe('high');
    });
  });

  describe('validateSaProvisionInput', () => {
    const check = (overrides: Partial<SaProvisionValidationInput>) =>
      validateSaProvisionInput(makeValidGenerateInput(overrides));

    it('returns null for valid generate and existing_pool inputs', () => {
      expect(check({})).toBeNull();
      expect(check({ createNewProject: true, projectId: '' })).toBeNull();
      expect(check({ sourceMode: 'existing_pool', gcpAccountId: '', projectId: '' })).toBeNull();
      expect(check({ authMode: 'generate_only', driveAdminAccountId: '' })).toBeNull();
    });

    it('validates generate source requirements', () => {
      expect(check({ gcpAccountId: '' })).toBe('请选择用于创建 SA 的 GCP OAuth 账号');
      expect(check({ createNewProject: false, projectId: '   ' })).toBe(
        '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」'
      );
    });

    it('validates existing_pool source requirements', () => {
      expect(check({ sourceMode: 'existing_pool', existingPoolId: '' })).toBe(
        '请选择一个已有 SA 号池'
      );
    });

    it('validates org_group auth mode requirements', () => {
      expect(check({ authMode: 'org_group', orgGroupAccountId: '' })).toBe(
        '域名组织群组模式请选择域名群组管理员 OAuth 账号'
      );
      expect(check({ authMode: 'org_group', groupEmail: '  ' })).toBe(
        '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）'
      );
      expect(
        check({
          authMode: 'org_group',
          orgGroupAccountId: 'acc-org',
          groupEmail: 'sa-pool@example.com',
        })
      ).toBeNull();
    });

    it('validates direct_sa auth mode requirements', () => {
      expect(check({ authMode: 'direct_sa', driveAdminAccountId: '' })).toBe(
        '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号'
      );
      expect(
        check({ authMode: 'direct_sa', driveAdminAccountId: 'acc-drive', selectedDriveIds: [] })
      ).toBe('请至少勾选 1 个目标共享盘');
      expect(
        check({
          authMode: 'direct_sa',
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
        })
      ).toBeNull();
    });
  });

  describe('getSaProvisionFieldErrors', () => {
    it('returns field-level errors for invalid generate, existing_pool, org_group, and direct_sa inputs', () => {
      expect(
        getSaProvisionFieldErrors(
          makeValidGenerateInput({
            gcpAccountId: '',
            createNewProject: false,
            projectId: '  ',
            saCount: 0,
            authMode: 'org_group',
            orgGroupAccountId: '',
            groupEmail: '  ',
          })
        )
      ).toEqual({
        gcpAccountId: '请选择用于创建 SA 的 GCP OAuth 账号',
        projectId: '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」',
        saCount: '签发数量需在 1～100 之间',
        existingPoolId: undefined,
        orgGroupAccountId: '域名组织群组模式请选择域名群组管理员 OAuth 账号',
        groupEmail: '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）',
        driveAdminAccountId: undefined,
        selectedDriveIds: undefined,
      });

      expect(
        getSaProvisionFieldErrors(
          makeValidGenerateInput({
            sourceMode: 'existing_pool',
            existingPoolId: '',
            authMode: 'direct_sa',
            driveAdminAccountId: '',
            selectedDriveIds: [],
          })
        )
      ).toEqual({
        gcpAccountId: undefined,
        projectId: undefined,
        saCount: undefined,
        existingPoolId: '请选择一个已有 SA 号池',
        orgGroupAccountId: undefined,
        groupEmail: undefined,
        driveAdminAccountId: '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号',
        selectedDriveIds: '请至少勾选 1 个目标共享盘',
      });
    });
  });

  describe('buildSaProvisionRequest', () => {
    it('builds trimmed generate payload with new pool name and default prefix fallback', () => {
      const req = buildSaProvisionRequest(
        makeValidGenerateInput({
          projectId: '  proj-1  ',
          newProjectName: '  Pool Proj  ',
          saPrefix: '   ',
          targetPoolId: '',
          newPoolName: '  Fresh Pool  ',
          authMode: 'org_group',
          orgGroupAccountId: 'acc-org',
          groupEmail: '  sa@example.com  ',
          groupName: '  SA Group  ',
          driveAdminAccountId: 'acc-drive',
          selectedDriveIds: ['drv-1'],
          driveRole: 'fileOrganizer',
        })
      );

      expect(req).toEqual({
        generate_sas: true,
        gcp_account_id: 'acc-gcp',
        project_id: 'proj-1',
        create_new_project: false,
        new_project_name: 'Pool Proj',
        sa_count: 20,
        sa_name_prefix: 'sf-sa',
        read_only_lock: true,
        pool_id: '',
        new_pool_name: 'Fresh Pool',
        auth_mode: 'org_group',
        org_group_account_id: 'acc-org',
        group_email: 'sa@example.com',
        group_name: 'SA Group',
        create_group_if_missing: true,
        drive_admin_account_id: 'acc-drive',
        drive_ids: ['drv-1'],
        drive_role: 'fileOrganizer',
        grant_group_to_drives: true,
      });
    });

    it('clears GCP/new-pool fields in existing_pool mode and omits drive_ids without drive admin', () => {
      const req = buildSaProvisionRequest(
        makeValidGenerateInput({
          sourceMode: 'existing_pool',
          createNewProject: true,
          existingPoolId: 'pool-99',
          newPoolName: 'Ignored Pool Name',
          authMode: 'free_group',
          driveAdminAccountId: '',
          selectedDriveIds: ['drv-1'],
        })
      );

      expect(req.generate_sas).toBe(false);
      expect(req.gcp_account_id).toBe('');
      expect(req.project_id).toBe('');
      expect(req.create_new_project).toBe(false);
      expect(req.pool_id).toBe('pool-99');
      expect(req.new_pool_name).toBe('');
      expect(req.org_group_account_id).toBe('');
      expect(req.drive_ids).toEqual([]);
      expect(req.grant_group_to_drives).toBe(false);
    });

    it('omits new_pool_name when targeting an existing pool in generate mode', () => {
      const req = buildSaProvisionRequest(
        makeValidGenerateInput({
          sourceMode: 'generate',
          targetPoolId: 'pool-target',
          newPoolName: 'Should Be Ignored',
        })
      );

      expect(req.pool_id).toBe('pool-target');
      expect(req.new_pool_name).toBe('');
    });
  });

  describe('formatRunButtonLabel', () => {
    it('returns running status message regardless of mode', () => {
      expect(
        formatRunButtonLabel({
          running: true,
          sourceMode: 'generate',
          saCount: 20,
          authMode: 'direct_sa',
          driveAdminAccountId: 'acc-1',
          selectedDriveCount: 3,
        })
      ).toBe('正在温和执行中（可在右上角任务抽屉暂停/停止）...');
    });

    it('formats labels for all auth modes and source modes', () => {
      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'generate',
          saCount: 15,
          authMode: 'generate_only',
          driveAdminAccountId: '',
          selectedDriveCount: 0,
        })
      ).toBe('开始签发 15 个 SA（仅入池不授权）');

      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'existing_pool',
          saCount: 20,
          authMode: 'org_group',
          driveAdminAccountId: 'acc-drive',
          selectedDriveCount: 2,
        })
      ).toBe('读取所选号池 SA + 自动拉入域名群组 + 授权 2 个网盘');

      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'generate',
          saCount: 20,
          authMode: 'org_group',
          driveAdminAccountId: '',
          selectedDriveCount: 2,
        })
      ).toBe('签发 20 个 SA + 自动拉入域名群组（网盘加群留待手动）');

      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'generate',
          saCount: 25,
          authMode: 'free_group',
          driveAdminAccountId: 'acc-drive',
          selectedDriveCount: 4,
        })
      ).toBe('签发 25 个 SA + 生成分批复制 + 自动加免费群组到 4 个网盘');

      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'existing_pool',
          saCount: 25,
          authMode: 'free_group',
          driveAdminAccountId: '',
          selectedDriveCount: 4,
        })
      ).toBe('读取所选号池 SA + 生成 10 个一批复制清单（手动加群）');

      expect(
        formatRunButtonLabel({
          running: false,
          sourceMode: 'generate',
          saCount: 10,
          authMode: 'direct_sa',
          driveAdminAccountId: 'acc-drive',
          selectedDriveCount: 3,
        })
      ).toBe('签发 10 个 SA + 管理员直加到 3 个共享盘');
    });
  });

  describe('formatSaProvisionReceiptSummary', () => {
    it('returns empty string for null report and formats completed or cancelled summaries', () => {
      expect(formatSaProvisionReceiptSummary(null)).toBe('');

      const minimal = formatSaProvisionReceiptSummary({
        project_id: 'proj-1',
        pool_id: 'pool-1',
        auth_mode: 'generate_only',
        created_sa_count: 0,
        created_sa_emails: [],
        target_sa_emails: ['sa-1@example.iam.gserviceaccount.com'],
        group_email: '',
        group_members_added: 0,
        group_members_skipped: 0,
        drive_perms_created: 0,
        drive_perms_updated: 0,
        drive_perms_skipped: 0,
        cancelled: false,
        duration_ms: 1500,
        steps: [],
        errors: [],
      });
      expect(minimal).toBe('执行回执已完成，耗时 1.5s，目标 SA 共 1 个');

      const full = formatSaProvisionReceiptSummary({
        project_id: 'proj-1',
        pool_id: 'pool-1',
        auth_mode: 'org_group',
        created_sa_count: 4,
        created_sa_emails: [],
        target_sa_emails: ['a@sa', 'b@sa'],
        group_email: 'g@example.com',
        group_members_added: 2,
        group_members_skipped: 1,
        drive_perms_created: 1,
        drive_perms_updated: 2,
        drive_perms_skipped: 3,
        cancelled: true,
        duration_ms: 12550,
        steps: [],
        errors: [],
      });
      expect(full).toBe(
        '执行回执：已手动停止，耗时 12.6s，新签发 SA 4 个，目标 SA 共 2 个，群组拉人新增 2、跳过 1，网盘权限新增 1、更新 2、跳过 3'
      );
    });
  });
});
