import { useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import type { SaProvisionAuthMode } from '../../../types';
import {
  SaAuthModeConfigurator,
  type SaAuthModeConfiguratorProps,
  type SaDriveRoleOption,
} from '../SaAuthModeConfigurator';

const orgAdminAccount = makeAccount({
  id: 'acc-org',
  name: 'Workspace Admin',
  email: 'org-admin@example.com',
  oauth_scopes:
    'https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/drive',
});

const driveAdminAccount = makeAccount({
  id: 'acc-drive',
  name: 'Drive Admin',
  email: 'drive-admin@example.com',
  oauth_scopes: 'https://www.googleapis.com/auth/drive',
});

const teamDrives = [
  makeDrive({ drive_id: 'drv-1', drive_name: 'Movies HD', is_team_drive: true }),
  makeDrive({ drive_id: 'drv-2', drive_name: 'TV Series', is_team_drive: true }),
];

interface HarnessProps {
  variant: 'wizard' | 'pool_modal';
  initialAuthMode?: SaProvisionAuthMode;
  initialOrgGroupAccountId?: string;
  initialGroupEmail?: string;
  initialDriveAdminAccountId?: string;
  initialDriveRole?: SaDriveRoleOption;
  initialSelectedDriveIds?: string[];
  drives?: SaAuthModeConfiguratorProps['teamDrives'];
  fallbackFreeGroupScanAccountId?: string;
  checkPoolId?: string;
  notify?: SaAuthModeConfiguratorProps['notify'];
}

function ConfiguratorHarness({
  variant,
  initialAuthMode = 'org_group',
  initialOrgGroupAccountId = '',
  initialGroupEmail = '',
  initialDriveAdminAccountId = '',
  initialDriveRole = 'reader',
  initialSelectedDriveIds = ['drv-1'],
  drives = teamDrives,
  fallbackFreeGroupScanAccountId = '',
  checkPoolId,
  notify = vi.fn(),
}: HarnessProps) {
  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>(initialAuthMode);
  const [orgGroupAccountId, setOrgGroupAccountId] = useState(initialOrgGroupAccountId);
  const [groupEmail, setGroupEmail] = useState(initialGroupEmail);
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);
  const [driveAdminAccountId, setDriveAdminAccountId] = useState(initialDriveAdminAccountId);
  const [driveRole, setDriveRole] = useState<SaDriveRoleOption>(initialDriveRole);
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(initialSelectedDriveIds);

  return (
    <SaAuthModeConfigurator
      variant={variant}
      oauthAccounts={[orgAdminAccount, driveAdminAccount]}
      teamDrives={drives}
      authMode={authMode}
      onAuthModeChange={setAuthMode}
      orgGroupAccountId={orgGroupAccountId}
      onOrgGroupAccountIdChange={setOrgGroupAccountId}
      groupEmail={groupEmail}
      onGroupEmailChange={setGroupEmail}
      groupName={groupName}
      onGroupNameChange={setGroupName}
      createGroupIfMissing={createGroupIfMissing}
      onCreateGroupIfMissingChange={setCreateGroupIfMissing}
      driveAdminAccountId={driveAdminAccountId}
      onDriveAdminAccountIdChange={setDriveAdminAccountId}
      driveRole={driveRole}
      onDriveRoleChange={setDriveRole}
      selectedDriveIds={selectedDriveIds}
      onSelectedDriveIdsChange={setSelectedDriveIds}
      fallbackFreeGroupScanAccountId={fallbackFreeGroupScanAccountId}
      checkPoolId={checkPoolId}
      notify={notify}
    />
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('SaAuthModeConfigurator', () => {
  describe('wizard variant', () => {
    it('switches across all 4 auth modes via accessible radiogroup and updates visible sections', async () => {
      const user = userEvent.setup();
      vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([]);

      render(<ConfiguratorHarness variant="wizard" initialAuthMode="org_group" />);

      const radioGroup = screen.getByRole('radiogroup', { name: '共享盘授权方式' });
      expect(radioGroup).toBeInTheDocument();
      expect(screen.getByPlaceholderText('sa-pool@your-domain.com')).toBeInTheDocument();
      expect(screen.getByText(/未选共享盘管理员时跳过自动授权/)).toBeInTheDocument();

      // Switch to free_group: triggers auto-fetch and shows free group UI
      await user.click(screen.getByRole('radio', { name: '免费 Google 群组' }));
      expect(
        screen.getByPlaceholderText('填已有或新建的 xxx@googlegroups.com（留空也能生成复制清单）')
      ).toBeInTheDocument();
      await waitFor(() => {
        expect(accountsApi.listFreeGroups).toHaveBeenCalledWith('', {
          signal: expect.any(AbortSignal),
        });
      });

      // Switch to direct_sa: hides manual notice and reveals drive role + target drives
      await user.click(screen.getByRole('radio', { name: '管理员直加共享盘' }));
      expect(screen.queryByText(/当前未填写共享盘管理员账号/)).not.toBeInTheDocument();
      expect(screen.getByText('Movies HD')).toBeInTheDocument();
      expect(screen.getByText('TV Series')).toBeInTheDocument();

      // Switch to generate_only: hides drive authorization section completely
      await user.click(screen.getByRole('radio', { name: '仅建号不授权' }));
      expect(screen.queryByText('Movies HD')).not.toBeInTheDocument();
      expect(screen.queryByText(/当前未填写共享盘管理员账号/)).not.toBeInTheDocument();
    });

    it('updates Google Groups external link and applies clicked free group chip', async () => {
      const user = userEvent.setup();
      const notify = vi.fn();
      vi.spyOn(accountsApi, 'listFreeGroups').mockResolvedValue([
        {
          email: 'media-sa@googlegroups.com',
          drive_names: ['Movies HD', 'TV Series', 'Anime'],
          source: 'drive_scan',
          manage_url: 'https://groups.google.com/g/media-sa/members',
        },
      ]);

      render(
        <ConfiguratorHarness
          variant="wizard"
          initialAuthMode="free_group"
          fallbackFreeGroupScanAccountId="acc-drive"
          notify={notify}
        />
      );

      const chip = await screen.findByRole('button', { name: /media-sa@googlegroups\.com/ });
      expect(chip).toHaveTextContent('已在 Movies HD、TV Series 等 3 盘');

      // Initially link points to my-groups
      const linkBefore = screen.getByRole('link', { name: '查看我的免费群' });
      expect(linkBefore).toHaveAttribute('href', 'https://groups.google.com/my-groups');

      // Clicking chip populates input and switches link to members page
      await user.click(chip);
      const linkAfter = screen.getByRole('link', { name: '打开该群成员页' });
      expect(linkAfter).toHaveAttribute('href', 'https://groups.google.com/g/media-sa/members');

      // Manual scan button uses fallback scan account and emits toast
      await user.click(screen.getByRole('button', { name: '从共享盘反查已有群' }));
      await waitFor(() => {
        expect(accountsApi.listFreeGroups).toHaveBeenLastCalledWith('acc-drive', {
          signal: expect.any(AbortSignal),
        });
        expect(notify).toHaveBeenCalledWith(
          'success',
          expect.stringContaining('已读取 1 个已有免费群组')
        );
      });
    });

    it('runs 600-member capacity pre-check, renders badges, toggles drives, and clears checks on admin change', async () => {
      const user = userEvent.setup();
      const notify = vi.fn();
      vi.spyOn(accountsApi, 'checkSaProvisionDrives').mockResolvedValueOnce([
        {
          drive_id: 'drv-1',
          drive_name: 'Movies HD',
          can_manage_members: true,
          domain_users_only: false,
          total_members: 560,
          group_members: 3,
          direct_sa_members: 20,
          remaining_slots: 40,
          already_present_count: 0,
          error: '',
        },
        {
          drive_id: 'drv-2',
          drive_name: 'TV Series',
          can_manage_members: false,
          domain_users_only: false,
          total_members: 10,
          group_members: 0,
          direct_sa_members: 0,
          remaining_slots: 590,
          already_present_count: 0,
          error: '',
        },
      ]);

      render(
        <ConfiguratorHarness
          variant="wizard"
          initialAuthMode="direct_sa"
          initialDriveAdminAccountId="acc-drive"
          initialSelectedDriveIds={['drv-1']}
          checkPoolId="pool-42"
          notify={notify}
        />
      );

      // Toggle second drive on
      const tvCheckbox = screen.getByLabelText(/TV Series/);
      expect(tvCheckbox).not.toBeChecked();
      await user.click(tvCheckbox);
      expect(tvCheckbox).toBeChecked();

      // Run capacity pre-check
      await user.click(screen.getByRole('button', { name: '预检共享盘成员水位' }));

      await waitFor(() => {
        expect(accountsApi.checkSaProvisionDrives).toHaveBeenCalledWith(
          {
            drive_admin_account_id: 'acc-drive',
            drive_ids: ['drv-1', 'drv-2'],
            pool_id: 'pool-42',
          },
          { signal: expect.any(AbortSignal) }
        );
      });

      expect(await screen.findByText(/· 560\/600/)).toBeInTheDocument();
      expect(screen.getByText('非管理员')).toBeInTheDocument();
      expect(screen.getByText(/剩 40 名额/)).toBeInTheDocument();
      expect(notify).toHaveBeenCalledWith(
        'success',
        '已完成 2 个共享盘的管理权限与 600 成员水位预检'
      );

      // Changing drive admin clears previous pre-check badges
      const adminSelect = screen.getByRole('combobox');
      await user.selectOptions(adminSelect, 'acc-org');
      expect(screen.queryByText(/· 560\/600/)).not.toBeInTheDocument();
    });

    it('renders empty-drives guidance when teamDrives is empty in wizard direct_sa mode', () => {
      render(<ConfiguratorHarness variant="wizard" initialAuthMode="direct_sa" drives={[]} />);
      expect(screen.getByText(/暂无已添加的共享盘/)).toBeInTheDocument();
    });
  });

  describe('pool_modal variant', () => {
    it('loads existing org groups, applies selected chip, and clears chips when admin changes', async () => {
      const user = userEvent.setup();
      const notify = vi.fn();
      vi.spyOn(accountsApi, 'listOrgGroups').mockResolvedValueOnce([
        { email: 'sa-a@example.com', name: 'SA A', direct_members_count: 12 },
        { email: 'sa-b@example.com', name: 'SA B', direct_members_count: 0 },
      ]);

      render(
        <ConfiguratorHarness
          variant="pool_modal"
          initialAuthMode="org_group"
          initialOrgGroupAccountId="acc-org"
          notify={notify}
        />
      );

      await user.click(screen.getByRole('button', { name: '读取已有群组' }));

      const chip = await screen.findByRole('button', { name: 'sa-a@example.com (12人)' });
      await user.click(chip);
      expect(screen.getByPlaceholderText('sa-pool@your-domain.com')).toHaveValue(
        'sa-a@example.com'
      );
      expect(notify).toHaveBeenCalledWith('success', '已读取 2 个域名群组');

      // Switching org admin account clears loaded chips
      const selects = screen.getAllByRole('combobox');
      await user.selectOptions(selects[0], 'acc-drive');
      expect(
        screen.queryByRole('button', { name: 'sa-a@example.com (12人)' })
      ).not.toBeInTheDocument();
    });

    it('surfaces api.listOrgGroups errors via notify and supports switching between the 3 pool_modal modes', async () => {
      const user = userEvent.setup();
      const notify = vi.fn();
      vi.spyOn(accountsApi, 'listOrgGroups').mockRejectedValueOnce(new Error('Directory API 403'));

      render(
        <ConfiguratorHarness
          variant="pool_modal"
          initialAuthMode="org_group"
          initialOrgGroupAccountId="acc-org"
          notify={notify}
        />
      );

      await user.click(screen.getByRole('button', { name: '读取已有群组' }));
      await waitFor(() => {
        expect(notify).toHaveBeenCalledWith('error', 'Directory API 403');
      });

      // Switch to free_group mode
      await user.click(screen.getByRole('button', { name: '模式 2 · 免费群组 (@googlegroups)' }));
      expect(screen.getByPlaceholderText('your-group@googlegroups.com')).toBeInTheDocument();

      // Switch to direct_sa mode and change drive role select
      await user.click(screen.getByRole('button', { name: '模式 3 · 管理员直加 SA' }));
      const selects = screen.getAllByRole('combobox');
      // Second select is drive role
      await user.selectOptions(selects[1], 'fileOrganizer');
      expect(selects[1]).toHaveValue('fileOrganizer');
    });
  });
});
