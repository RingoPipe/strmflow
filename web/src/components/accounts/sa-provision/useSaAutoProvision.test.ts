import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type { GcpProjectBrief, SaProvisionRunReport } from '../../../types/accounts';
import * as appDomainsStore from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';
import { useSaAutoProvision, type SaAutoProvisionTabProps } from './useSaAutoProvision';

const gcpAccount = makeAccount({
  id: 'acc-gcp',
  name: 'GCP Builder',
  email: 'builder@example.com',
  client_id: '1234567890-abc.apps.googleusercontent.com',
  oauth_scopes:
    'https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/drive',
});

const orgAccount = makeAccount({
  id: 'acc-org',
  name: 'Workspace Admin',
  email: 'org@example.com',
  oauth_scopes:
    'https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/drive',
});

const basicDriveAccount = makeAccount({
  id: 'acc-drive',
  name: 'Drive Only',
  email: 'drive@example.com',
  oauth_scopes: 'https://www.googleapis.com/auth/drive',
});

const saAccount = makeAccount({
  id: 'sa-1',
  name: 'SA 1',
  email: 'sa-1@proj.iam.gserviceaccount.com',
  auth_type: 'service_account',
});

const teamDrive = makeDrive({
  drive_id: 'drv-team',
  drive_name: 'Team Movies',
  is_team_drive: true,
});
const personalDrive = makeDrive({
  drive_id: 'drv-personal',
  drive_name: 'My Drive',
  is_team_drive: false,
});

const pool1 = makePool({ id: 'pool-1', name: 'Pool One', account_ids: ['sa-1'] });
const pool2 = makePool({ id: 'pool-2', name: 'Pool Two', account_ids: ['sa-1', 'sa-2'] });

function makeReport(overrides: Partial<SaProvisionRunReport> = {}): SaProvisionRunReport {
  return {
    project_id: 'proj-1',
    pool_id: 'pool-new',
    auth_mode: 'free_group',
    created_sa_count: 20,
    created_sa_emails: ['sa1@proj-1.iam.gserviceaccount.com'],
    target_sa_emails: ['sa1@proj-1.iam.gserviceaccount.com'],
    group_email: 'pool@googlegroups.com',
    group_members_added: 0,
    group_members_skipped: 0,
    drive_perms_created: 0,
    drive_perms_updated: 0,
    drive_perms_skipped: 0,
    cancelled: false,
    duration_ms: 1200,
    steps: [{ stage: 'create_sas', ok: true, message: 'Created 20 SAs' }],
    errors: [],
    ...overrides,
  };
}

function makeHookProps(overrides: Partial<SaAutoProvisionTabProps> = {}): SaAutoProvisionTabProps {
  return {
    accounts: [basicDriveAccount, gcpAccount, orgAccount, saAccount],
    pools: [pool1, pool2],
    drives: [teamDrive, personalDrive],
    onOpenAddOAuth: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useSaAutoProvision', () => {
  it('initializes defaults from capable accounts, pools, and team drives only', () => {
    const { result } = renderHook(() => useSaAutoProvision(makeHookProps()));

    expect(result.current.sourceMode).toBe('generate');
    expect(result.current.authMode).toBe('free_group');
    expect(result.current.gcpAccountId).toBe('acc-gcp');
    expect(result.current.selectedGcpHasScope).toBe(true);
    expect(result.current.orgGroupAccountId).toBe('acc-org');
    expect(result.current.existingPoolId).toBe('pool-1');
    expect(result.current.teamDrives.map((d) => d.drive_id)).toEqual(['drv-team']);
    expect(result.current.selectedDriveIds).toEqual(['drv-team']);
    expect(result.current.oauthAccounts.map((a) => a.id)).toEqual([
      'acc-drive',
      'acc-gcp',
      'acc-org',
    ]);
    expect(result.current.saCount).toBe(20);
    expect(result.current.projectedProjectSas).toBe(20);
  });

  it('loads GCP projects, auto-selects first project, inspects missing SA count on selection, and resets on account change', async () => {
    const projectsInitial: GcpProjectBrief[] = [
      {
        project_id: 'proj-a',
        name: 'Project A',
        lifecycle_state: 'ACTIVE',
        existing_sa_count: 15,
        drive_api_enabled: true,
      },
      {
        project_id: 'proj-b',
        name: 'Project B',
        lifecycle_state: 'ACTIVE',
        existing_sa_count: null,
        drive_api_enabled: null,
      },
    ];
    const projectsInspected: GcpProjectBrief[] = [
      {
        project_id: 'proj-a',
        name: 'Project A',
        lifecycle_state: 'ACTIVE',
        existing_sa_count: 15,
        drive_api_enabled: true,
      },
      {
        project_id: 'proj-b',
        name: 'Project B',
        lifecycle_state: 'ACTIVE',
        existing_sa_count: 25,
        drive_api_enabled: false,
      },
    ];

    const listSpy = vi
      .spyOn(accountsApi, 'listGcpProjects')
      .mockResolvedValueOnce(projectsInitial)
      .mockResolvedValueOnce(projectsInspected);
    const props = makeHookProps();
    const { result } = renderHook(() => useSaAutoProvision(props));

    await act(async () => {
      await result.current.handleLoadProjects();
    });

    expect(listSpy).toHaveBeenCalledWith('acc-gcp', '', { signal: expect.any(AbortSignal) });
    expect(result.current.projectId).toBe('proj-a');
    expect(result.current.projectedProjectSas).toBe(35);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已读取 2 个活跃 GCP 项目' })
    );

    // Selecting proj-b (existing_sa_count == null) triggers lazy inspection
    await act(async () => {
      result.current.handleProjectSelect('proj-b');
      await Promise.resolve();
    });

    expect(listSpy).toHaveBeenLastCalledWith('acc-gcp', 'proj-b', {
      signal: expect.any(AbortSignal),
    });
    expect(result.current.projectId).toBe('proj-b');
    expect(result.current.projectedProjectSas).toBe(45);

    // Selecting proj-a (already has existing_sa_count) does NOT trigger another fetch
    act(() => {
      result.current.handleProjectSelect('proj-a');
    });
    expect(listSpy).toHaveBeenCalledTimes(2);

    // Changing GCP account clears projects and projectId
    act(() => {
      result.current.handleGcpAccountChange('acc-drive');
    });
    expect(result.current.gcpAccountId).toBe('acc-drive');
    expect(result.current.selectedGcpHasScope).toBe(false);
    expect(result.current.projects).toEqual([]);
    expect(result.current.projectId).toBe('');
  });

  it('handles missing gcpAccountId and SERVICE_DISABLED errors when loading projects', async () => {
    const props = makeHookProps({ accounts: [basicDriveAccount] });
    const { result } = renderHook(() => useSaAutoProvision(props));

    await act(async () => {
      await result.current.handleLoadProjects();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请先选择一个 GCP OAuth 账号' })
    );

    vi.spyOn(accountsApi, 'listGcpProjects').mockRejectedValueOnce(
      new Error('SERVICE_DISABLED: Cloud Resource Manager API has not been used in project 123')
    );

    act(() => {
      result.current.handleGcpAccountChange('acc-drive');
    });
    await act(async () => {
      await result.current.handleLoadProjects();
    });

    expect(result.current.gcpApiError).toContain('SERVICE_DISABLED');
    expect(result.current.loadingProjects).toBe(false);
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({
        type: 'error',
        text: 'SERVICE_DISABLED: Cloud Resource Manager API has not been used in project 123',
      })
    );
  });

  it('loads and clears existing pool SA email previews and surfaces API errors', async () => {
    const emailSpy = vi
      .spyOn(accountsApi, 'getPoolSaEmails')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        pool_name: 'Pool One',
        count: 2,
        emails: ['a@sa.iam', 'b@sa.iam'],
        chunks: [['a@sa.iam', 'b@sa.iam']],
      })
      .mockRejectedValueOnce(new Error('pool not found'));

    const props = makeHookProps();
    const { result } = renderHook(() => useSaAutoProvision(props));

    await act(async () => {
      await result.current.handleLoadExistingPoolEmails('');
    });
    expect(emailSpy).not.toHaveBeenCalled();

    await act(async () => {
      await result.current.handleLoadExistingPoolEmails('pool-1');
    });
    expect(result.current.poolEmailsPreview).toEqual(['a@sa.iam', 'b@sa.iam']);

    act(() => {
      result.current.handleExistingPoolChange('pool-2');
    });
    expect(result.current.existingPoolId).toBe('pool-2');
    expect(result.current.poolEmailsPreview).toBeNull();

    await act(async () => {
      await result.current.handleLoadExistingPoolEmails('pool-2');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'pool not found' })
    );
    expect(result.current.loadingPoolEmails).toBe(false);
  });

  it('validates before running, executes runSaProvision, refreshes, and handles report warnings/errors', async () => {
    const props = makeHookProps();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const runSpy = vi.spyOn(accountsApi, 'runSaProvision');
    const { result } = renderHook(() => useSaAutoProvision(props));

    // Invalid: generate mode with empty projectId and createNewProject=false
    await act(async () => {
      await result.current.handleRun();
    });
    expect(runSpy).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」',
      })
    );

    // Valid run with zero errors
    act(() => {
      result.current.setProjectId('proj-1');
    });
    runSpy.mockResolvedValueOnce(makeReport({ errors: [] }));

    await act(async () => {
      await result.current.handleRun();
    });

    expect(runSpy).toHaveBeenCalledTimes(1);
    expect(result.current.report?.created_sa_count).toBe(20);
    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'success', text: '全自动 SA 签发/授权流程执行完成' })
    );
    expect(result.current.running).toBe(false);

    // Valid run with partial report errors including SERVICE_DISABLED
    runSpy.mockResolvedValueOnce(
      makeReport({
        errors: ['SERVICE_DISABLED: iam.googleapis.com has not been used in project 123'],
      })
    );

    await act(async () => {
      await result.current.handleRun();
    });

    expect(result.current.gcpApiError).toContain('SERVICE_DISABLED');
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({
        type: 'info',
        text: '任务已结束，共 1 条告警或错误，请查看下方回执',
      })
    );

    // Rejected runSaProvision
    runSpy.mockRejectedValueOnce(new Error('has not been used in project 999'));
    await act(async () => {
      await result.current.handleRun();
    });

    expect(result.current.gcpApiError).toBe('has not been used in project 999');
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: 'has not been used in project 999' })
    );
    expect(result.current.running).toBe(false);
  });

  it('cancels in-flight project and pool email requests on account or pool switch and ignores stale responses', async () => {
    let resolveProjects!: (list: GcpProjectBrief[]) => void;
    let projectSignal: AbortSignal | undefined;
    vi.spyOn(accountsApi, 'listGcpProjects').mockImplementation((_accId, _pid, opts) => {
      projectSignal = opts?.signal;
      return new Promise<GcpProjectBrief[]>((resolve) => {
        resolveProjects = resolve;
      });
    });

    let resolvePoolEmails!: (resp: {
      pool_id: string;
      pool_name: string;
      count: number;
      emails: string[];
      chunks: string[][];
    }) => void;
    let poolSignal: AbortSignal | undefined;
    vi.spyOn(accountsApi, 'getPoolSaEmails').mockImplementation((_pid, opts) => {
      poolSignal = opts?.signal;
      return new Promise((resolve) => {
        resolvePoolEmails = resolve;
      });
    });

    const props = makeHookProps();
    const { result } = renderHook(() => useSaAutoProvision(props));

    let loadProjectsPromise!: Promise<void>;
    act(() => {
      loadProjectsPromise = result.current.handleLoadProjects();
    });
    expect(result.current.loadingProjects).toBe(true);
    expect(projectSignal?.aborted).toBe(false);

    act(() => {
      result.current.handleGcpAccountChange('acc-drive');
    });
    expect(projectSignal?.aborted).toBe(true);
    expect(result.current.loadingProjects).toBe(false);

    await act(async () => {
      resolveProjects([
        {
          project_id: 'stale-proj',
          name: 'Stale Project',
          lifecycle_state: 'ACTIVE',
          existing_sa_count: 5,
          drive_api_enabled: true,
        },
      ]);
      await loadProjectsPromise;
    });

    expect(result.current.projects).toEqual([]);
    expect(result.current.projectId).toBe('');
    expect(getToasts()).toHaveLength(0);

    let loadPoolPromise!: Promise<void>;
    act(() => {
      loadPoolPromise = result.current.handleLoadExistingPoolEmails('pool-1');
    });
    expect(result.current.loadingPoolEmails).toBe(true);
    expect(poolSignal?.aborted).toBe(false);

    act(() => {
      result.current.handleExistingPoolChange('pool-2');
    });
    expect(poolSignal?.aborted).toBe(true);
    expect(result.current.loadingPoolEmails).toBe(false);

    await act(async () => {
      resolvePoolEmails({
        pool_id: 'pool-1',
        pool_name: 'Pool One',
        count: 1,
        emails: ['stale@sa.iam'],
        chunks: [['stale@sa.iam']],
      });
      await loadPoolPromise;
    });

    expect(result.current.poolEmailsPreview).toBeNull();
    expect(getToasts()).toHaveLength(0);
  });

  it('clears corresponding field errors when form setters update values', async () => {
    const { result } = renderHook(() => useSaAutoProvision(makeHookProps()));

    // Trigger projectId and saCount errors
    act(() => {
      result.current.setSaCount(0);
    });
    await act(async () => {
      await result.current.handleRun();
    });
    expect(result.current.fieldErrors.projectId).toBeTruthy();
    expect(result.current.fieldErrors.saCount).toBeTruthy();

    act(() => {
      result.current.setCreateNewProject(true);
      result.current.setSaCount(20);
    });
    expect(result.current.fieldErrors.projectId).toBeUndefined();
    expect(result.current.fieldErrors.saCount).toBeUndefined();

    // Switch to org_group and trigger orgGroupAccountId + groupEmail errors
    act(() => {
      result.current.setAuthMode('org_group');
      result.current.setOrgGroupAccountId('');
      result.current.setGroupEmail('');
    });
    await act(async () => {
      await result.current.handleRun();
    });
    expect(result.current.fieldErrors.orgGroupAccountId).toBeTruthy();
    expect(result.current.fieldErrors.groupEmail).toBeTruthy();

    act(() => {
      result.current.setOrgGroupAccountId('acc-org');
      result.current.setGroupEmail('pool@example.com');
    });
    expect(result.current.fieldErrors.orgGroupAccountId).toBeUndefined();
    expect(result.current.fieldErrors.groupEmail).toBeUndefined();

    // Switch to direct_sa and clear driveAdminAccountId + selectedDriveIds errors
    act(() => {
      result.current.setAuthMode('direct_sa');
      result.current.setDriveAdminAccountId('');
      result.current.setSelectedDriveIds([]);
    });
    await act(async () => {
      await result.current.handleRun();
    });
    expect(result.current.fieldErrors.driveAdminAccountId).toBeTruthy();
    expect(result.current.fieldErrors.selectedDriveIds).toBeTruthy();

    act(() => {
      result.current.setDriveAdminAccountId('acc-drive');
      result.current.setSelectedDriveIds(['drv-team']);
    });
    expect(result.current.fieldErrors.driveAdminAccountId).toBeUndefined();
    expect(result.current.fieldErrors.selectedDriveIds).toBeUndefined();

    // Switching sourceMode clears all field errors
    act(() => {
      result.current.setSourceMode('existing_pool');
    });
    expect(result.current.sourceMode).toBe('existing_pool');
    expect(result.current.fieldErrors).toEqual({});
  });
});
