import { afterEach, describe, expect, it, vi } from 'vitest';
import type { SaCleanupReport } from '../../../types/accounts';
import {
  buildDirectExecuteConfirmOptions,
  buildPoolExecuteConfirmOptions,
  getDirectCleanupExecuteNotification,
  getPoolCleanupResultNotification,
  scrollElementIntoView,
  validatePoolCleanupExecution,
} from './saCleanupExecutionHelpers';

function makeReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 100,
    total_matched: 3,
    total_executed: 0,
    drive_matched: 2,
    drive_revoked: 0,
    drive_items: [],
    is_free_google_group: false,
    free_group_manage_url: '',
    org_group_email: '',
    org_group_members_matched: 0,
    org_group_members_removed: 0,
    org_group_members: [],
    org_group_will_delete: false,
    org_group_deleted: false,
    gcp_sas_matched: 1,
    gcp_sas_deleted: 0,
    gcp_sas: [],
    local_sas_matched: 0,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [],
    errors: [],
    ...overrides,
  };
}

describe('saCleanupExecutionHelpers', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('validates pool cleanup preflight stages, field errors, and dry-run prerequisite', () => {
    const baseStages = {
      revokeDrive: true,
      removeOrgMembers: false,
      deleteOrgGroup: false,
      deleteGcpSas: false,
      deleteLocalSas: false,
      deletePool: false,
    };
    const validInput = {
      revokeDrive: true,
      driveAdminId: 'acc-1',
      selectedDriveIds: ['drv-1'],
      removeOrgMembers: false,
      deleteOrgGroup: false,
      isFreeGroupEmailInput: false,
      orgGroupAdminId: '',
      groupEmail: '',
      deleteGcpSas: false,
      gcpAccountId: '',
    };

    expect(
      validatePoolCleanupExecution({
        dryRun: true,
        report: null,
        stages: { ...baseStages, revokeDrive: false },
        validationInput: validInput,
        validateFields: () => true,
      })
    ).toEqual({ ok: false, errorToast: '请至少勾选 1 个清理阶段' });

    expect(
      validatePoolCleanupExecution({
        dryRun: true,
        report: null,
        stages: baseStages,
        validationInput: { ...validInput, driveAdminId: '' },
        validateFields: () => false,
      })
    ).toEqual({ ok: false, errorToast: '共享盘收回：请选择共享盘管理员账号' });

    expect(
      validatePoolCleanupExecution({
        dryRun: false,
        report: makeReport({ dry_run: true, total_matched: 0 }),
        stages: baseStages,
        validationInput: validInput,
        validateFields: () => true,
      })
    ).toEqual({ ok: false, errorToast: '请先执行 Dry-Run 预览并核对匹配清单' });

    expect(
      validatePoolCleanupExecution({
        dryRun: false,
        report: makeReport({ dry_run: true, total_matched: 2 }),
        stages: baseStages,
        validationInput: validInput,
        validateFields: () => true,
      })
    ).toEqual({ ok: true });
  });

  it('formats pool and direct cleanup notifications accurately', () => {
    expect(getPoolCleanupResultNotification(makeReport({ total_matched: 5 }), true)).toEqual({
      type: 'info',
      message: 'Dry-Run 预览完成：共匹配 5 项待清理（尚未改动任何数据）',
    });

    expect(
      getPoolCleanupResultNotification(
        makeReport({ dry_run: false, total_matched: 5, total_executed: 5, errors: [] }),
        false
      )
    ).toEqual({
      type: 'success',
      message: '清理完成：共执行 5 / 5 项',
    });

    expect(
      getPoolCleanupResultNotification(
        makeReport({
          dry_run: false,
          total_matched: 5,
          total_executed: 3,
          errors: ['err1', 'err2'],
        }),
        false
      )
    ).toEqual({
      type: 'info',
      message: '清理结束：已执行 3 项，含 2 条告警或错误',
    });

    expect(
      getDirectCleanupExecuteNotification(
        makeReport({
          drive_revoked: 4,
          org_group_members_removed: 2,
          gcp_sas_deleted: 3,
          local_sas_deleted: 3,
        })
      )
    ).toBe('联动清理完成：收回共享盘 4、移出群组 2、删 GCP SA 3、删本地 SA 3');
  });

  it('builds confirmation dialog options for direct and pool cleanup', () => {
    expect(buildDirectExecuteConfirmOptions(3)).toEqual({
      title: '执行 SA 联动清理',
      message: '确认对所选 3 个 SA 执行联动清理？\n仅清理所选 SA，不会移除整个群组或删除号池。',
      confirmLabel: '确认清理',
    });

    expect(
      buildPoolExecuteConfirmOptions(makeReport({ drive_matched: 2, gcp_sas_matched: 1 }), 'Pool A')
    ).toEqual({
      title: '执行号池清理',
      message: '确认执行号池清理操作？\n将依次执行：收回共享盘权限 2 条、删除 GCP 云端 SA 1 个。',
      confirmLabel: '确认清理',
    });
  });

  it('scrolls element into view safely honoring prefers-reduced-motion', () => {
    expect(() => scrollElementIntoView(null)).not.toThrow();

    const scrollIntoView = vi.fn();
    const el = { scrollIntoView } as unknown as HTMLElement;

    vi.spyOn(window, 'matchMedia').mockReturnValue({
      matches: false,
    } as MediaQueryList);
    scrollElementIntoView(el);
    expect(scrollIntoView).toHaveBeenLastCalledWith({ behavior: 'smooth', block: 'nearest' });

    vi.spyOn(window, 'matchMedia').mockReturnValue({
      matches: true,
    } as MediaQueryList);
    scrollElementIntoView(el);
    expect(scrollIntoView).toHaveBeenLastCalledWith({ behavior: 'auto', block: 'nearest' });
  });
});
