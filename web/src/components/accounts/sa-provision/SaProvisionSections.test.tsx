import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import { TooltipProvider } from '../../ui/Tooltip';
import { ExistingPoolSourceSection } from './ExistingPoolSourceSection';
import { GcpProjectQuotaSection } from './GcpProjectQuotaSection';
import { SaAuthExecutionPanel } from './SaAuthExecutionPanel';
import { SaProvisionToolbar } from './SaProvisionToolbar';
import { SaSourceConfigPanel } from './SaSourceConfigPanel';
import type { SaAutoProvisionController } from './useSaAutoProvision';

const gcpAccount = makeAccount({
  id: 'acc-gcp',
  name: 'GCP Builder',
  email: 'builder@example.com',
  client_id: '123456-xyz.apps.googleusercontent.com',
  oauth_scopes:
    'https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/drive',
});

const legacyAccount = makeAccount({
  id: 'acc-legacy',
  name: 'Legacy Drive',
  email: 'legacy@example.com',
  oauth_scopes: '',
});

const pools = [
  makePool({ id: 'pool-1', name: 'Main SA Pool', account_ids: ['sa-1', 'sa-2'] }),
  makePool({ id: 'pool-2', name: 'Backup Pool', account_ids: ['sa-3'] }),
];

const drives = [makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Team', is_team_drive: true })];

function makeController(
  overrides: Partial<SaAutoProvisionController> = {}
): SaAutoProvisionController {
  return {
    oauthAccounts: [gcpAccount, legacyAccount],
    teamDrives: drives,
    gcpCapableAccounts: [gcpAccount],
    sourceMode: 'generate',
    setSourceMode: vi.fn(),
    gcpAccountId: 'acc-gcp',
    handleGcpAccountChange: vi.fn(),
    selectedGcpAccount: gcpAccount,
    selectedGcpHasScope: true,
    projects: [],
    loadingProjects: false,
    gcpApiError: '',
    setGcpApiError: vi.fn(),
    showHostApiLinks: false,
    setShowHostApiLinks: vi.fn(),
    createNewProject: false,
    setCreateNewProject: vi.fn(),
    projectId: 'proj-1',
    setProjectId: vi.fn(),
    handleProjectSelect: vi.fn(),
    newProjectName: 'StrmFlow SA Pool',
    setNewProjectName: vi.fn(),
    saCount: 20,
    setSaCount: vi.fn(),
    saPrefix: 'sf-sa',
    setSaPrefix: vi.fn(),
    readOnlyLock: true,
    setReadOnlyLock: vi.fn(),
    targetPoolId: '',
    setTargetPoolId: vi.fn(),
    newPoolName: '',
    setNewPoolName: vi.fn(),
    existingPoolId: 'pool-1',
    handleExistingPoolChange: vi.fn(),
    poolEmailsPreview: null,
    loadingPoolEmails: false,
    authMode: 'generate_only',
    setAuthMode: vi.fn(),
    orgGroupAccountId: '',
    setOrgGroupAccountId: vi.fn(),
    groupEmail: '',
    setGroupEmail: vi.fn(),
    groupName: 'StrmFlow SA Pool',
    setGroupName: vi.fn(),
    createGroupIfMissing: true,
    setCreateGroupIfMissing: vi.fn(),
    driveAdminAccountId: '',
    setDriveAdminAccountId: vi.fn(),
    selectedDriveIds: ['drv-1'],
    setSelectedDriveIds: vi.fn(),
    driveRole: 'reader',
    setDriveRole: vi.fn(),
    running: false,
    report: null,
    selectedProject: undefined,
    projectedProjectSas: 20,
    fieldErrors: {},
    runButtonLabel: '开始签发 20 个 SA（仅入池不授权）',
    handleLoadProjects: vi.fn().mockResolvedValue(undefined),
    handleLoadExistingPoolEmails: vi.fn().mockResolvedValue(undefined),
    handleRun: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('SaProvisionSections', () => {
  describe('SaProvisionToolbar', () => {
    it('triggers OAuth scope shortcuts and toggles proactive GCP API check card', async () => {
      const user = userEvent.setup();
      const onOpenAddOAuth = vi.fn();
      const onToggleHostApiLinks = vi.fn();
      const onDismissHostApiLinks = vi.fn();

      const { rerender } = render(
        <SaProvisionToolbar
          clientId="123456-xyz.apps.googleusercontent.com"
          highlightOrgGroup={false}
          gcpApiError=""
          showHostApiLinks={false}
          onToggleHostApiLinks={onToggleHostApiLinks}
          onDismissHostApiLinks={onDismissHostApiLinks}
          onOpenAddOAuth={onOpenAddOAuth}
        />
      );

      await user.click(screen.getByRole('button', { name: '+ 授权 GCP 建号账号' }));
      expect(onOpenAddOAuth).toHaveBeenLastCalledWith('gcp_sa_builder');

      await user.click(screen.getByRole('button', { name: '+ 授权域名群组管理员' }));
      expect(onOpenAddOAuth).toHaveBeenLastCalledWith('org_group_admin');

      await user.click(screen.getByRole('button', { name: '+ 授权共享盘管理员' }));
      expect(onOpenAddOAuth).toHaveBeenLastCalledWith('readwrite');

      await user.click(screen.getByRole('button', { name: 'API 检查' }));
      expect(onToggleHostApiLinks).toHaveBeenCalledTimes(1);

      // Proactive card renders when showHostApiLinks && !gcpApiError
      rerender(
        <SaProvisionToolbar
          clientId="123456-xyz.apps.googleusercontent.com"
          highlightOrgGroup={true}
          gcpApiError=""
          showHostApiLinks={true}
          onToggleHostApiLinks={onToggleHostApiLinks}
          onDismissHostApiLinks={onDismissHostApiLinks}
          onOpenAddOAuth={onOpenAddOAuth}
        />
      );
      expect(screen.getByText(/宿主 GCP 项目 API 检查（123456）/)).toBeInTheDocument();

      // Suppressed when gcpApiError is already shown inline
      rerender(
        <SaProvisionToolbar
          clientId="123456-xyz.apps.googleusercontent.com"
          highlightOrgGroup={true}
          gcpApiError="SERVICE_DISABLED"
          showHostApiLinks={true}
          onToggleHostApiLinks={onToggleHostApiLinks}
          onDismissHostApiLinks={onDismissHostApiLinks}
          onOpenAddOAuth={onOpenAddOAuth}
        />
      );
      expect(
        screen.queryByRole('button', { name: /宿主 GCP 项目 API 检查（123456）/ })
      ).not.toBeInTheDocument();
      const collapsedWrapper = screen
        .getByText(/宿主 GCP 项目 API 检查（123456）/)
        .closest('[data-state]');
      expect(collapsedWrapper).toHaveAttribute('data-state', 'closed');
      expect(collapsedWrapper).toHaveAttribute('aria-hidden', 'true');
      expect(collapsedWrapper).toHaveAttribute('inert');
    });
  });

  describe('SaSourceConfigPanel & ExistingPoolSourceSection', () => {
    it('switches between generate and existing_pool modes and renders email copy box when preview loaded', async () => {
      const user = userEvent.setup();
      const ctrl = makeController({ sourceMode: 'generate' });

      const { rerender } = render(
        <TooltipProvider>
          <SaSourceConfigPanel ctrl={ctrl} pools={pools} onOpenAddOAuth={vi.fn()} />
        </TooltipProvider>
      );

      expect(screen.getByText('SA 来源配置')).toBeInTheDocument();
      expect(screen.getByText('GCP 建号账号 (A)')).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '使用已有号池 (2)' }));
      expect(ctrl.setSourceMode).toHaveBeenCalledWith('existing_pool');

      const existingCtrl = makeController({
        sourceMode: 'existing_pool',
        existingPoolId: 'pool-1',
        poolEmailsPreview: [
          'sa-1@proj.iam.gserviceaccount.com',
          'sa-2@proj.iam.gserviceaccount.com',
        ],
        groupEmail: 'pool@googlegroups.com',
      });

      rerender(
        <TooltipProvider>
          <SaSourceConfigPanel ctrl={existingCtrl} pools={pools} onOpenAddOAuth={vi.fn()} />
        </TooltipProvider>
      );

      expect(screen.getByText('选择已有 SA 号池')).toBeInTheDocument();
      await user.selectOptions(screen.getByRole('combobox'), 'pool-2');
      expect(existingCtrl.handleExistingPoolChange).toHaveBeenCalledWith('pool-2');

      await user.click(screen.getByRole('button', { name: '自动新建 SA' }));
      expect(existingCtrl.setSourceMode).toHaveBeenCalledWith('generate');

      await user.click(screen.getByRole('button', { name: '展开 10 个一批邮箱复制' }));
      expect(existingCtrl.handleLoadExistingPoolEmails).toHaveBeenCalledWith('pool-1');
      expect(screen.getByText(/sa-1@proj\.iam\.gserviceaccount\.com/)).toBeInTheDocument();
    });

    it('disables preview button when no pool is selected or while loading', () => {
      const { rerender } = render(
        <TooltipProvider>
          <ExistingPoolSourceSection
            pools={pools}
            existingPoolId=""
            onExistingPoolChange={vi.fn()}
            poolEmailsPreview={null}
            loadingPoolEmails={false}
            onLoadExistingPoolEmails={vi.fn()}
            groupEmail=""
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '展开 10 个一批邮箱复制' })).toBeDisabled();

      rerender(
        <TooltipProvider>
          <ExistingPoolSourceSection
            pools={pools}
            existingPoolId="pool-1"
            onExistingPoolChange={vi.fn()}
            poolEmailsPreview={null}
            loadingPoolEmails={true}
            onLoadExistingPoolEmails={vi.fn()}
            groupEmail=""
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '展开 10 个一批邮箱复制' })).toBeDisabled();
    });
  });

  describe('GcpProjectQuotaSection', () => {
    it('renders scope warning, project dropdown with Drive API badge, presets, clamping, and risk levels', async () => {
      const user = userEvent.setup();
      const onOpenAddOAuth = vi.fn();

      const ctrl = makeController({
        gcpAccountId: 'acc-legacy',
        selectedGcpAccount: legacyAccount,
        selectedGcpHasScope: false,
        projects: [
          {
            project_id: 'proj-1',
            name: 'Media Proj',
            lifecycle_state: 'ACTIVE',
            existing_sa_count: 15,
            drive_api_enabled: true,
          },
        ],
        selectedProject: {
          project_id: 'proj-1',
          name: 'Media Proj',
          lifecycle_state: 'ACTIVE',
          existing_sa_count: 15,
          drive_api_enabled: true,
        },
        projectedProjectSas: 35,
      });

      const { rerender } = render(
        <TooltipProvider>
          <GcpProjectQuotaSection ctrl={ctrl} pools={pools} onOpenAddOAuth={onOpenAddOAuth} />
        </TooltipProvider>
      );

      // Missing scope warning & quick OAuth CTA
      expect(screen.getByText(/当前账号未检测到 \[GCP建号\] 权限/)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: '立即授权 GCP 建号账号' }));
      expect(onOpenAddOAuth).toHaveBeenCalledWith('gcp_sa_builder');

      // Drive API badge & medium risk banner
      expect(screen.getByText('Drive API 已启用')).toBeInTheDocument();
      expect(screen.getByText(/中等水位提示/)).toBeInTheDocument();

      // Selecting from project dropdown calls handleProjectSelect
      await user.selectOptions(screen.getByLabelText('选择 GCP 项目'), 'proj-1');
      expect(ctrl.handleProjectSelect).toHaveBeenCalledWith('proj-1');

      // SA count preset click & number input clamping
      await user.click(screen.getByRole('button', { name: '30 个' }));
      expect(ctrl.setSaCount).toHaveBeenCalledWith(30);

      const countInput = screen.getByRole('spinbutton');
      fireEvent.change(countInput, { target: { value: '250' } });
      expect(ctrl.setSaCount).toHaveBeenLastCalledWith(100);

      // High risk banner + createNewProject inputs + existing targetPoolId hides newPoolName
      const createNewCtrl = makeController({
        createNewProject: true,
        projectedProjectSas: 65,
        targetPoolId: 'pool-1',
      });
      rerender(
        <TooltipProvider>
          <GcpProjectQuotaSection
            ctrl={createNewCtrl}
            pools={pools}
            onOpenAddOAuth={onOpenAddOAuth}
          />
        </TooltipProvider>
      );

      fireEvent.change(screen.getByLabelText('新项目显示名'), {
        target: { value: 'Pool Project 2' },
      });
      expect(createNewCtrl.setNewProjectName).toHaveBeenCalledWith('Pool Project 2');

      fireEvent.change(screen.getByLabelText('自定义 Project ID'), {
        target: { value: 'custom-proj-id-2' },
      });
      expect(createNewCtrl.setProjectId).toHaveBeenCalledWith('custom-proj-id-2');

      expect(screen.getByText(/高风控预警/)).toBeInTheDocument();
      expect(screen.queryByPlaceholderText(/新号池名称/)).not.toBeInTheDocument();
    });

    it('handles account loading/errors, manual project ID, Drive API auto-enable badge, safe risk, and pool/lock controls', async () => {
      const user = userEvent.setup();
      const ctrl = makeController({
        gcpAccountId: 'acc-gcp',
        gcpCapableAccounts: [],
        selectedGcpHasScope: false,
        loadingProjects: false,
        gcpApiError: 'SERVICE_DISABLED',
        projects: [],
        selectedProject: {
          project_id: 'proj-2',
          name: 'Auto Drive Proj',
          lifecycle_state: 'ACTIVE',
          existing_sa_count: 5,
          drive_api_enabled: false,
        },
        projectedProjectSas: 25,
        targetPoolId: '',
        readOnlyLock: true,
      });

      render(
        <TooltipProvider>
          <GcpProjectQuotaSection ctrl={ctrl} pools={pools} onOpenAddOAuth={vi.fn()} />
        </TooltipProvider>
      );

      expect(screen.getByText(/尚未授权带 GCP 建号权限/)).toBeInTheDocument();
      expect(screen.getByText('Drive API 将自动启用')).toBeInTheDocument();
      expect(screen.getByText(/安全水位：签发后预计 25 个 SA/)).toBeInTheDocument();

      fireEvent.change(screen.getByRole('combobox', { name: /GCP 建号账号/ }), {
        target: { value: 'acc-legacy' },
      });
      expect(ctrl.handleGcpAccountChange).toHaveBeenCalledWith('acc-legacy');

      await user.click(screen.getByRole('button', { name: '读取 GCP 项目' }));
      expect(ctrl.handleLoadProjects).toHaveBeenCalledTimes(1);

      fireEvent.change(screen.getByLabelText('GCP Project ID'), {
        target: { value: 'custom-proj' },
      });
      expect(ctrl.setProjectId).toHaveBeenCalledWith('custom-proj');

      fireEvent.change(screen.getByLabelText('SA ID 前缀'), {
        target: { value: 'media-sa' },
      });
      expect(ctrl.setSaPrefix).toHaveBeenCalledWith('media-sa');

      fireEvent.change(screen.getByLabelText('归属号池'), {
        target: { value: 'pool-1' },
      });
      expect(ctrl.setTargetPoolId).toHaveBeenCalledWith('pool-1');

      fireEvent.change(screen.getByLabelText('新号池名称'), {
        target: { value: 'Fresh Pool' },
      });
      expect(ctrl.setNewPoolName).toHaveBeenCalledWith('Fresh Pool');

      await user.click(screen.getByRole('switch', { name: /新签发的 SA 默认启用本地只读安全锁/ }));
      expect(ctrl.setReadOnlyLock).toHaveBeenCalledWith(false);
    });
  });

  describe('SaAuthExecutionPanel & accessibility', () => {
    it('invokes handleRun on click, disables run button when running, and passes axe-core', async () => {
      const user = userEvent.setup();
      vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);

      const ctrl = makeController({ running: false });
      const { container, rerender } = render(
        <TooltipProvider>
          <main>
            <h1>SA 自动签发</h1>
            <SaAuthExecutionPanel ctrl={ctrl} />
          </main>
        </TooltipProvider>
      );

      const runBtn = screen.getByRole('button', { name: '开始签发 20 个 SA（仅入池不授权）' });
      expect(runBtn).toBeEnabled();
      await user.click(runBtn);
      expect(ctrl.handleRun).toHaveBeenCalledTimes(1);

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      rerender(
        <TooltipProvider>
          <main>
            <h1>SA 自动签发</h1>
            <SaAuthExecutionPanel
              ctrl={makeController({
                running: true,
                runButtonLabel: '正在温和执行中（可在右上角任务抽屉暂停/停止）...',
              })}
            />
          </main>
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: /正在温和执行中/ })).toBeDisabled();
    });

    it('forwards all auth form patches to controller setters in existing_pool org_group mode', async () => {
      const user = userEvent.setup();
      vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);

      const ctrl = makeController({
        sourceMode: 'existing_pool',
        existingPoolId: 'pool-1',
        authMode: 'org_group',
        driveAdminAccountId: 'acc-gcp',
        selectedDriveIds: ['drv-1'],
        driveRole: 'reader',
      });

      render(
        <TooltipProvider>
          <SaAuthExecutionPanel ctrl={ctrl} />
        </TooltipProvider>
      );

      fireEvent.change(screen.getByRole('combobox', { name: /域名群组管理员/ }), {
        target: { value: 'acc-gcp' },
      });
      expect(ctrl.setOrgGroupAccountId).toHaveBeenCalledWith('acc-gcp');

      fireEvent.change(screen.getByLabelText('目标组织群组邮箱'), {
        target: { value: 'pool@example.com' },
      });
      expect(ctrl.setGroupEmail).toHaveBeenCalledWith('pool@example.com');

      fireEvent.change(screen.getByLabelText('群组显示名'), {
        target: { value: 'Media SA Pool' },
      });
      expect(ctrl.setGroupName).toHaveBeenCalledWith('Media SA Pool');

      await user.click(screen.getByRole('switch', { name: /自动调用 Admin Directory API/ }));
      expect(ctrl.setCreateGroupIfMissing).toHaveBeenCalledWith(false);

      fireEvent.change(screen.getByRole('combobox', { name: /共享盘管理员/ }), {
        target: { value: 'acc-legacy' },
      });
      expect(ctrl.setDriveAdminAccountId).toHaveBeenCalledWith('acc-legacy');

      await user.click(screen.getByRole('button', { name: /内容管理员/ }));
      expect(ctrl.setDriveRole).toHaveBeenCalledWith('fileOrganizer');

      await user.click(screen.getByRole('checkbox', { name: /Movies Team/ }));
      expect(ctrl.setSelectedDriveIds).toHaveBeenCalledWith([]);

      await user.click(screen.getByRole('radio', { name: '仅建号不授权' }));
      expect(ctrl.setAuthMode).toHaveBeenCalledWith('generate_only');
    });
  });
});
